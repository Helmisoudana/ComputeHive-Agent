// src/infrastructure/storage/http_storage.rs

//! Adaptateur StoragePort : API HTTP du serveur, avec le même jeton Bearer que le gRPC.
use super::artifact_cache::{sha256_file, valid_sha};
use super::filesystem::set_readonly;
use crate::application::ports::{ArtifactRow, StoragePort, StorePort};
use crate::config::Config;
use crate::domain::{safe_component, JobFile, Resume};
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use reqwest::{header, Body, Client, RequestBuilder, StatusCode};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;
use tracing::warn;

const ATTEMPTS: u32 = 5;

/// Erreur HTTP permettant de distinguer les réponses définitives
/// des réponses temporaires.
#[derive(Debug)]
struct HttpStatusFailure(StatusCode);

impl std::fmt::Display for HttpStatusFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}

impl std::error::Error for HttpStatusFailure {}

/// Statuts HTTP qui justifient une nouvelle tentative.
fn is_retryable_status(status: StatusCode) -> bool {
    status.is_server_error()
        || status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
}

/// Classe les erreurs de stockage pour décider si une préparation peut être retentée par le scheduler.
pub fn is_retryable_error(error: &anyhow::Error) -> bool {
    for cause in error.chain() {
        if let Some(failure) = cause.downcast_ref::<HttpStatusFailure>() {
            return is_retryable_status(failure.0);
        }
        if let Some(network) = cause.downcast_ref::<reqwest::Error>() {
            return network.is_timeout() || network.is_connect();
        }
    }
    false
}

pub struct HttpStorage {
    base: RwLock<String>,
    token: String,
    client: Client,
    cfg: Config,
    store: Arc<dyn StorePort>,
}

impl HttpStorage {
    fn base_url(&self) -> String {
        self.base.read().unwrap().clone()
    }

    pub fn new(
        base: String,
        token: String,
        cfg: Config,
        store: Arc<dyn StorePort>,
    ) -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build()?;

        Ok(Self {
            base: RwLock::new(base.trim().trim_end_matches('/').to_string()),
            token: token.trim().to_string(),
            client,
            cfg,
            store,
        })
    }

    fn auth(&self, request: RequestBuilder) -> RequestBuilder {
        if self.token.is_empty() {
            request
        } else {
            request.bearer_auth(&self.token)
        }
    }

    /// Vérifie que l'URL pointe vers l'API Checkpoint du serveur et que le Bearer est accepté.
    ///
    /// La clé volontairement invalide doit être rejetée par CheckpointKey (HTTP 400).
    /// HTTP 404 indique généralement que l'URL pointe vers app-main au lieu d'app-scheduling.
    pub async fn validate_endpoint(&self) -> Result<()> {
        let url = format!(
            "{}/api/checkpoints/__agent_preflight__/attempts/0/epochs/0",
            self.base_url()
        );
        let response = self
            .auth(self.client.get(&url))
            .send()
            .await
            .with_context(|| format!("API stockage inaccessible : {url}"))?;
        let status = response.status();

        if status == StatusCode::BAD_REQUEST {
            return Ok(());
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            bail!(
                "authentification stockage refusée (HTTP {status}) : vérifier COMPUTEHIVE_AGENTS_TOKEN"
            );
        }
        if status == StatusCode::NOT_FOUND {
            bail!(
                "route Checkpoint absente (HTTP 404) sur {url} : en Docker Compose, utiliser app-scheduling:8081 ; en modulith, utiliser le port 8080"
            );
        }
        bail!("prévalidation de l'API stockage échouée : HTTP {status} sur {url}")
    }

    /// `<job>/attempts/<n>/epochs/<n>` : rien d'autre ne doit entrer dans l'URL.
    fn checkpoint_url(&self, key: &str) -> Result<String> {
        let parts: Vec<&str> = key.split('/').collect();

        match parts.as_slice() {
            [job, "attempts", a, "epochs", e]
                if safe_component(job).is_ok()
                    && a.parse::<u64>().is_ok()
                    && e.parse::<u32>().is_ok() =>
            {
                Ok(format!("{}/api/checkpoints/{key}", self.base_url()))
            }
            _ => bail!("clé de checkpoint invalide : {key}"),
        }
    }

    /// Télécharge dans le cache (nommé par le sha256),
    /// en reprenant un `.part` interrompu.
    async fn download(
        &self,
        url: &str,
        sha: &str,
        size: Option<u64>,
        kind: &str,
        job_id: &str,
    ) -> Result<PathBuf> {
        if !valid_sha(sha) {
            bail!("sha256 invalide");
        }

        if let Some(path) = self.store.artifact_path(sha)? {
            if sha256_file(&path).await?.eq_ignore_ascii_case(sha) {
                let _ = self.store.artifact_touch(sha);
                return Ok(path);
            }
        }

        if let Some(size) = size {
            let max = self.cfg.cache_quota_gb.saturating_mul(1_000_000_000);
            self.store.evict(size, max)?;

            if self.store.artifacts_total_size()?.saturating_add(size) > max {
                bail!("quota du cache dépassé");
            }
        }

        let dir = self.cfg.cache_dir().join(sha);
        tokio::fs::create_dir_all(&dir).await?;

        let part = dir.join("data.part");
        let mut last = anyhow!("téléchargement échoué");

        for attempt in 0..ATTEMPTS {
            match self.try_download(url, &part, size).await {
                Ok(()) => {
                    if !sha256_file(&part).await?.eq_ignore_ascii_case(sha) {
                        let _ = tokio::fs::remove_file(&part).await;
                        last = anyhow!("sha256 différent (fichier corrompu)");

                        if attempt + 1 < ATTEMPTS {
                            tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                        }

                        continue;
                    }

                    let data = dir.join("data");
                    let _ = tokio::fs::remove_file(&data).await;

                    tokio::fs::rename(&part, &data).await?;
                    set_readonly(&data);

                    self.store.artifact_register(&ArtifactRow {
                        sha256: sha.to_string(),
                        kind: kind.to_string(),
                        job_id: job_id.to_string(),
                        size: tokio::fs::metadata(&data).await?.len(),
                        origin: "cached".into(),
                        pinned: false,
                    })?;

                    return Ok(data);
                }

                Err(e) => {
                    warn!("GET {url}, essai {} : {e:#}", attempt + 1);

                    let retryable = e
                        .downcast_ref::<HttpStatusFailure>()
                        .map(|failure| is_retryable_status(failure.0))
                        .unwrap_or(true);

                    last = e;

                    if !retryable {
                        warn!("GET {url} : erreur définitive, arrêt des tentatives");
                        break;
                    }

                    if attempt + 1 < ATTEMPTS {
                        tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                    }
                }
            }
        }

        Err(last)
    }

    async fn try_download(&self, url: &str, part: &Path, size: Option<u64>) -> Result<()> {
        let offset = tokio::fs::metadata(part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        if size.is_some_and(|s| s > 0 && offset == s) {
            return Ok(());
        }

        let mut request = self.auth(self.client.get(url));

        if offset > 0 {
            request = request.header(header::RANGE, format!("bytes={offset}-"));
        }

        let mut response = request.send().await?;

        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            tokio::fs::remove_file(part).await?;
            bail!("plage refusée, on repart de zéro");
        }

        if !response.status().is_success() {
            return Err(HttpStatusFailure(response.status()).into());
        }

        let append = response.status() == StatusCode::PARTIAL_CONTENT;

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(part)
            .await?;

        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk).await?;
        }

        file.flush().await?;

        Ok(())
    }
}

#[async_trait]
impl StoragePort for HttpStorage {
    async fn validate_endpoint(&self) -> Result<()> {
        HttpStorage::validate_endpoint(self).await
    }

    fn set_base_url(&self, url: &str) -> Result<()> {
        let parsed = reqwest::Url::parse(url).context("URL storage invalide")?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            bail!("URL storage doit être une URL HTTP(S) absolue");
        }
        *self.base.write().unwrap() = url.trim().trim_end_matches('/').to_string();
        Ok(())
    }

    async fn upload_checkpoint(&self, key: &str, path: &Path, sha: &str, size: u64) -> Result<()> {
        let url = self.checkpoint_url(key)?;
        let mut last = anyhow!("dépôt échoué");

        for attempt in 0..ATTEMPTS {
            let file = tokio::fs::File::open(path)
                .await
                .context("checkpoint illisible")?;

            let sent = self
                .auth(self.client.put(&url))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .header(header::CONTENT_LENGTH, size)
                .header("X-Checkpoint-Sha256", sha)
                .body(Body::wrap_stream(ReaderStream::new(file)))
                .send()
                .await;

            match sent {
                Ok(r) if r.status().is_success() => {
                    return Ok(());
                }

                Ok(r) => {
                    let status = r.status();

                    if !is_retryable_status(status) {
                        bail!("dépôt refusé : HTTP {status}");
                    }

                    last = anyhow!("HTTP {status}");
                }

                Err(e) => {
                    last = e.into();
                }
            }

            warn!("PUT {url}, essai {} : {last:#}", attempt + 1);

            if attempt + 1 < ATTEMPTS {
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
            }
        }

        Err(last)
    }

    async fn upload_result(&self, path: &Path, sha: &str, size: u64) -> Result<()> {
        if !valid_sha(sha) {
            bail!("sha256 du résultat invalide");
        }
        let url = format!("{}/api/files/{sha}", self.base_url());
        let mut last = anyhow!("dépôt du résultat échoué");

        for attempt in 0..ATTEMPTS {
            let actual_size = tokio::fs::metadata(path)
                .await
                .with_context(|| format!("résultat introuvable: {}", path.display()))?
                .len();
            if actual_size != size {
                bail!("le résultat a changé avant l'upload: taille attendue {size}, actuelle {actual_size}");
            }
            let file = tokio::fs::File::open(path)
                .await
                .with_context(|| format!("résultat illisible: {}", path.display()))?;
            let response = self
                .auth(self.client.put(&url))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .header(header::CONTENT_LENGTH, size)
                .body(Body::wrap_stream(ReaderStream::new(file)))
                .send()
                .await;
            match response {
                Ok(r) if r.status().is_success() => {
                    // Le backend répond avec le reçu (key, sha256, sizeBytes).
                    let status = r.status();
                    let receipt: serde_json::Value = r
                        .json()
                        .await
                        .context("réponse de dépôt du résultat invalide")?;
                    let received_sha = receipt
                        .get("sha256")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let received_size = receipt
                        .get("sizeBytes")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(u64::MAX);
                    if !received_sha.eq_ignore_ascii_case(sha) || received_size != size {
                        bail!("reçu serveur incohérent (HTTP {status}): sha={received_sha}, taille={received_size}");
                    }
                    return Ok(());
                }
                Ok(r) => {
                    let status = r.status();
                    if !is_retryable_status(status) {
                        let body = r.text().await.unwrap_or_default();
                        bail!("dépôt du résultat refusé : HTTP {status} {body}");
                    }
                    last = anyhow!("HTTP {status}");
                }
                Err(e) => last = e.into(),
            }
            warn!(
                "PUT {url}, dépôt résultat, essai {} : {last:#}",
                attempt + 1
            );
            if attempt + 1 < ATTEMPTS {
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
            }
        }
        Err(last)
    }

    async fn fetch_checkpoint(&self, resume: &Resume, job_id: &str) -> Result<PathBuf> {
        let url = self.checkpoint_url(&resume.key)?;

        self.download(&url, &resume.sha256, None, "checkpoint", job_id)
            .await
    }

    async fn fetch_file(&self, file: &JobFile, job_id: &str) -> Result<PathBuf> {
        safe_component(&file.key)?;

        let url = format!("{}/api/files/{}", self.base_url(), file.key);

        self.download(&url, &file.sha256, Some(file.size_bytes), "file", job_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retryable_http_statuses() {
        assert!(is_retryable_status(StatusCode::REQUEST_TIMEOUT));
        assert!(is_retryable_status(StatusCode::TOO_MANY_REQUESTS));
        assert!(is_retryable_status(StatusCode::INTERNAL_SERVER_ERROR));
        assert!(is_retryable_status(StatusCode::BAD_GATEWAY));
        assert!(is_retryable_status(StatusCode::SERVICE_UNAVAILABLE));
        assert!(is_retryable_status(StatusCode::GATEWAY_TIMEOUT));
    }

    #[test]
    fn permanent_http_statuses() {
        assert!(!is_retryable_status(StatusCode::BAD_REQUEST));
        assert!(!is_retryable_status(StatusCode::UNAUTHORIZED));
        assert!(!is_retryable_status(StatusCode::FORBIDDEN));
        assert!(!is_retryable_status(StatusCode::NOT_FOUND));
        assert!(!is_retryable_status(StatusCode::CONFLICT));
    }

    #[test]
    fn classifies_permanent_and_transient_storage_errors() {
        let transient: anyhow::Error = HttpStatusFailure(StatusCode::SERVICE_UNAVAILABLE).into();
        let permanent: anyhow::Error = HttpStatusFailure(StatusCode::NOT_FOUND).into();
        assert!(is_retryable_error(&transient));
        assert!(!is_retryable_error(&permanent));
        assert!(!is_retryable_error(&anyhow!("fichier local introuvable")));
    }
}
