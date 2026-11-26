use crate::application::ports::*;
use crate::config::Config;
use crate::domain::*;
use crate::infrastructure::storage::artifact_cache::{sha256_file, valid_sha};
use crate::infrastructure::storage::filesystem::set_readonly;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use hmac::{Hmac, Mac};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::Sha256;
use std::{
    io::SeekFrom,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::{sleep, timeout},
};
use tracing::{info, warn};

type HmacSha256 = Hmac<Sha256>;

/// Ticket = hex(json(claims)) + "." + hex(HMAC-SHA256(secret, json)). Émis par le serveur.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketClaims {
    pub op: String, // GET | PUT
    pub job_id: String,
    pub attempt_id: i64,
    pub artifact_id: Option<String>, // None = joker
    pub sha256: Option<String>,      // None = joker
    pub exp: i64,                    // epoch secondes
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn verify_ticket(secret: &str, ticket: &str) -> Result<TicketClaims> {
    let (p, s) = ticket.split_once('.').context("ticket mal formé")?;
    let payload = hex::decode(p).context("ticket hex")?;
    let sig = hex::decode(s).context("signature hex")?;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| anyhow!("{e}"))?;
    mac.update(&payload);
    mac.verify_slice(&sig)
        .map_err(|_| anyhow!("signature du ticket invalide"))?;
    let c: TicketClaims = serde_json::from_slice(&payload)?;
    if c.exp < now_secs() {
        bail!("ticket expiré");
    }
    Ok(c)
}

/// Fabrique un ticket signé (même format que celui émis par le serveur).
pub fn sign_ticket(secret: &str, claims: &TicketClaims) -> Result<String> {
    let payload = serde_json::to_vec(claims)?;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| anyhow!("{e}"))?;
    mac.update(&payload);
    Ok(format!(
        "{}.{}",
        hex::encode(&payload),
        hex::encode(mac.finalize().into_bytes())
    ))
}

#[derive(Debug, Serialize, Deserialize)]
struct Req {
    op: String,
    ticket: String,
    artifact_id: String,
    sha256: String,
    size: u64,
    kind: String,
    job_id: String,
    attempt_id: i64,
    file_name: String,
    offset: u64,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Resp {
    ok: bool,
    error: Option<String>,
    size: u64,
    offset: u64,
}

async fn write_msg<T: Serialize>(s: &mut TcpStream, m: &T) -> Result<()> {
    let b = serde_json::to_vec(m)?;
    s.write_all(&(b.len() as u32).to_be_bytes()).await?;
    s.write_all(&b).await?;
    s.flush().await?;
    Ok(())
}

async fn read_msg<T: DeserializeOwned>(s: &mut TcpStream) -> Result<T> {
    let mut l = [0u8; 4];
    s.read_exact(&mut l).await?;
    let n = u32::from_be_bytes(l) as usize;
    if n > 65536 {
        bail!("en-tête trop grand");
    }
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).await?;
    Ok(serde_json::from_slice(&b)?)
}

pub struct P2p {
    cfg: Config,
    store: Arc<dyn StorePort>,
}

impl P2p {
    pub fn new(cfg: Config, store: Arc<dyn StorePort>) -> Self {
        Self { cfg, store }
    }

    fn dir(&self, sha: &str) -> PathBuf {
        self.cfg.cache_dir().join(sha)
    }

    // ------------------------------------------------------------ serveur

    pub async fn listen(self: Arc<Self>) -> Result<()> {
        let listener = TcpListener::bind(&self.cfg.p2p_bind)
            .await
            .with_context(|| format!("bind P2P {}", self.cfg.p2p_bind))?;
        info!("P2P à l'écoute sur {}", self.cfg.p2p_bind);
        let sem = Arc::new(Semaphore::new(16));
        loop {
            let (sock, peer) = listener.accept().await?;
            let permit = match sem.clone().try_acquire_owned() {
                Ok(p) => p,
                Err(_) => {
                    warn!("P2P: trop de connexions, refus de {peer}");
                    continue;
                }
            };
            let me = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                match timeout(Duration::from_secs(6 * 3600), me.handle(sock)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => warn!("P2P {peer}: {e:#}"),
                    Err(_) => warn!("P2P {peer}: timeout"),
                }
            });
        }
    }

    async fn reply_err(&self, s: &mut TcpStream, msg: &str) -> Result<()> {
        write_msg(
            s,
            &Resp {
                ok: false,
                error: Some(msg.to_string()),
                ..Default::default()
            },
        )
        .await
    }

    async fn handle(&self, mut s: TcpStream) -> Result<()> {
        let req: Req = timeout(Duration::from_secs(15), read_msg(&mut s))
            .await
            .context("timeout en-tête")??;
        let claims = match verify_ticket(&self.cfg.ticket_secret, &req.ticket) {
            Ok(c) => c,
            Err(e) => return self.reply_err(&mut s, &e.to_string()).await,
        };
        let authorized = claims.op == req.op
            && claims.job_id == req.job_id
            && claims.attempt_id == req.attempt_id
            && claims
                .artifact_id
                .as_deref()
                .map_or(true, |a| a == req.artifact_id)
            && claims.sha256.as_deref().map_or(true, |h| h == req.sha256);
        if !authorized {
            return self
                .reply_err(&mut s, "ticket non autorisé pour cette opération")
                .await;
        }
        if !valid_sha(&req.sha256) {
            return self.reply_err(&mut s, "sha256 invalide").await;
        }
        match req.op.as_str() {
            "GET" => self.serve_get(s, req).await,
            "PUT" => self.serve_put(s, req).await,
            _ => self.reply_err(&mut s, "opération inconnue").await,
        }
    }

    async fn serve_get(&self, mut s: TcpStream, req: Req) -> Result<()> {
        let path = match self.store.artifact_path(&req.sha256)? {
            Some(p) => p,
            None => return self.reply_err(&mut s, "artefact introuvable").await,
        };
        let mut f = tokio::fs::File::open(&path).await?;
        let size = f.metadata().await?.len();
        if req.offset > size {
            return self.reply_err(&mut s, "offset invalide").await;
        }
        f.seek(SeekFrom::Start(req.offset)).await?;
        let _ = self.store.artifact_touch(&req.sha256);
        write_msg(
            &mut s,
            &Resp {
                ok: true,
                error: None,
                size,
                offset: req.offset,
            },
        )
        .await?;
        tokio::io::copy(&mut f, &mut s).await?;
        s.flush().await?;
        Ok(())
    }

    async fn serve_put(&self, mut s: TcpStream, req: Req) -> Result<()> {
        if req.size == 0 {
            return self.reply_err(&mut s, "artefact vide").await;
        }
        if self.store.artifact_path(&req.sha256)?.is_some() {
            return write_msg(
                &mut s,
                &Resp {
                    ok: true,
                    error: None,
                    size: req.size,
                    offset: req.size,
                },
            )
            .await;
        }
        let max = self.cfg.cache_quota_gb.saturating_mul(1_000_000_000);
        if self.store.artifacts_total_size()?.saturating_add(req.size) > max {
            self.store.evict(req.size, max)?;
            if self.store.artifacts_total_size()?.saturating_add(req.size) > max {
                return self.reply_err(&mut s, "quota disque dépassé").await;
            }
        }
        let dir = self.dir(&req.sha256);
        tokio::fs::create_dir_all(&dir).await?;
        let part = dir.join("data.part");
        let mut offset = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if offset >= req.size {
            let _ = tokio::fs::remove_file(&part).await;
            offset = 0;
        }
        write_msg(
            &mut s,
            &Resp {
                ok: true,
                error: None,
                size: req.size,
                offset,
            },
        )
        .await?;
        let remaining = req.size - offset;
        let mut f = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .await?;
        let mut lim = (&mut s).take(remaining);
        let n = tokio::io::copy(&mut lim, &mut f).await?;
        f.flush().await?;
        drop(f);
        if n != remaining {
            bail!("transfert interrompu ({n}/{remaining}), reprise possible");
        }
        let h = sha256_file(&part).await?;
        if h != req.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return self.reply_err(&mut s, "hash mismatch").await;
        }
        let data = dir.join("data");
        tokio::fs::rename(&part, &data).await?;
        set_readonly(&data);
        let durable = req.kind == "checkpoint" || req.kind == "result";
        self.store.artifact_register(&ArtifactRow {
            sha256: req.sha256.clone(),
            kind: req.kind.clone(),
            job_id: req.job_id.clone(),
            size: req.size,
            origin: "received".into(),
            pinned: durable,
        })?;
        if req.kind == "checkpoint" {
            self.store.prune_checkpoints(&req.job_id, 2)?;
        }
        write_msg(
            &mut s,
            &Resp {
                ok: true,
                error: None,
                size: req.size,
                offset: req.size,
            },
        )
        .await
    }

    // ------------------------------------------------------------ client

    async fn try_get(
        &self,
        src: &ArtifactSource,
        job_id: &str,
        attempt_id: i64,
    ) -> Result<PathBuf> {
        let dir = self.dir(&src.sha256);
        tokio::fs::create_dir_all(&dir).await?;
        let part = dir.join("data.part");
        let mut offset = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if offset > src.size_bytes {
            let _ = tokio::fs::remove_file(&part).await;
            offset = 0;
        }
        let mut s = timeout(Duration::from_secs(15), TcpStream::connect(&src.agent_addr))
            .await
            .context("connexion pair: timeout")??;
        write_msg(
            &mut s,
            &Req {
                op: "GET".into(),
                ticket: src.ticket.clone(),
                artifact_id: src.artifact_id.clone(),
                sha256: src.sha256.clone(),
                size: src.size_bytes,
                kind: src.kind.clone(),
                job_id: job_id.to_string(),
                attempt_id,
                file_name: src.file_name.clone(),
                offset,
            },
        )
        .await?;
        let resp: Resp = read_msg(&mut s).await?;
        if !resp.ok {
            bail!("pair a refusé: {}", resp.error.unwrap_or_default());
        }
        if resp.size != src.size_bytes {
            bail!("taille inattendue ({} != {})", resp.size, src.size_bytes);
        }
        let remaining = src.size_bytes - offset;
        if remaining > 0 {
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part)
                .await?;
            let mut lim = (&mut s).take(remaining);
            let n = tokio::io::copy(&mut lim, &mut f).await?;
            f.flush().await?;
            if n != remaining {
                bail!("téléchargement interrompu ({n}/{remaining})");
            }
        }
        let h = sha256_file(&part).await?;
        if h != src.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            bail!("hash mismatch (artefact corrompu)");
        }
        let data = dir.join("data");
        tokio::fs::rename(&part, &data).await?;
        set_readonly(&data);
        self.store.artifact_register(&ArtifactRow {
            sha256: src.sha256.clone(),
            kind: src.kind.clone(),
            job_id: job_id.to_string(),
            size: src.size_bytes,
            origin: "cached".into(),
            pinned: true,
        })?;
        Ok(data)
    }

    async fn try_put(&self, sink: &Sink, path: &Path, m: &PushMeta) -> Result<()> {
        let mut s = timeout(Duration::from_secs(15), TcpStream::connect(&sink.addr))
            .await
            .context("connexion sink: timeout")??;
        write_msg(
            &mut s,
            &Req {
                op: "PUT".into(),
                ticket: sink.ticket.clone(),
                artifact_id: m.artifact_id.clone(),
                sha256: m.sha256.clone(),
                size: m.size,
                kind: m.kind.clone(),
                job_id: m.job_id.clone(),
                attempt_id: m.attempt_id,
                file_name: m.file_name.clone(),
                offset: 0,
            },
        )
        .await?;
        let r: Resp = read_msg(&mut s).await?;
        if !r.ok {
            bail!("sink a refusé: {}", r.error.unwrap_or_default());
        }
        if r.offset >= m.size {
            return Ok(()); // déjà présent
        }
        let mut f = tokio::fs::File::open(path).await?;
        f.seek(SeekFrom::Start(r.offset)).await?;
        let mut lim = f.take(m.size - r.offset);
        tokio::io::copy(&mut lim, &mut s).await?;
        s.flush().await?;
        let fin: Resp = read_msg(&mut s).await?;
        if !fin.ok {
            bail!("sink: {}", fin.error.unwrap_or_default());
        }
        Ok(())
    }
}

#[async_trait]
impl TransferPort for P2p {
    async fn fetch(&self, src: &ArtifactSource, job_id: &str, attempt_id: i64) -> Result<PathBuf> {
        if !valid_sha(&src.sha256) {
            bail!("sha256 invalide");
        }
        if let Some(p) = self.store.artifact_path(&src.sha256)? {
            let _ = self.store.artifact_touch(&src.sha256);
            let _ = self.store.artifact_pin(&src.sha256, true);
            return Ok(p);
        }
        // Le quota doit aussi s'appliquer aux téléchargements (sinon le disque se remplit sans limite).
        let max = self.cfg.cache_quota_gb.saturating_mul(1_000_000_000);
        if self
            .store
            .artifacts_total_size()?
            .saturating_add(src.size_bytes)
            > max
        {
            self.store.evict(src.size_bytes, max)?;
            if self
                .store
                .artifacts_total_size()?
                .saturating_add(src.size_bytes)
                > max
            {
                bail!(
                    "quota du cache dépassé ({} Go), rien à évincer",
                    self.cfg.cache_quota_gb
                );
            }
        }
        let mut last: Option<anyhow::Error> = None;
        for i in 0..6u64 {
            match self.try_get(src, job_id, attempt_id).await {
                Ok(p) => return Ok(p),
                Err(e) => {
                    warn!("fetch {} tentative {}: {e:#}", src.artifact_id, i + 1);
                    last = Some(e);
                    sleep(Duration::from_secs((1u64 << i).min(20))).await;
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("téléchargement échoué")))
    }

    async fn push(&self, sink: &Sink, path: &Path, meta: &PushMeta) -> Result<()> {
        let mut last: Option<anyhow::Error> = None;
        for i in 0..6u64 {
            match self.try_put(sink, path, meta).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    warn!("push {} tentative {}: {e:#}", meta.artifact_id, i + 1);
                    last = Some(e);
                    sleep(Duration::from_secs((1u64 << i).min(20))).await;
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("envoi échoué")))
    }
}
