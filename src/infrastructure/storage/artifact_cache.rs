use super::filesystem::set_readonly;
use crate::application::ports::{ArtifactPort, ArtifactRow, StorePort};
use crate::config::Config;
use crate::domain::ArtifactSource;
use anyhow::{bail, Result};
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::{path::PathBuf, sync::Arc};
use tokio::io::AsyncReadExt;

pub async fn sha256_file(path: &Path) -> Result<String> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn valid_sha(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Adaptateur ArtifactPort. Rôle « Source Agent » : publie un fichier local dans le cache P2P.
pub struct FsArtifacts {
    cfg: Config,
    store: Arc<dyn StorePort>,
}

impl FsArtifacts {
    pub fn new(cfg: Config, store: Arc<dyn StorePort>) -> Self {
        Self { cfg, store }
    }
}

#[async_trait]
impl ArtifactPort for FsArtifacts {
    async fn hash_file(&self, path: &Path) -> Result<String> {
        sha256_file(path).await
    }

    async fn publish(&self, file: &Path, kind: &str) -> Result<ArtifactSource> {
        let meta = tokio::fs::metadata(file).await?;
        if !meta.is_file() {
            bail!(
                "{} n'est pas un fichier (archive les dossiers en .tar/.tar.gz)",
                file.display()
            );
        }
        let sha = sha256_file(file).await?;
        let dir = self.cfg.cache_dir().join(&sha);
        tokio::fs::create_dir_all(&dir).await?;
        let data = dir.join("data");
        if !data.exists() {
            let part = dir.join("data.part");
            tokio::fs::copy(file, &part).await?;
            tokio::fs::rename(&part, &data).await?;
            set_readonly(&data);
        }
        self.store.artifact_register(&ArtifactRow {
            sha256: sha.clone(),
            kind: kind.to_string(),
            job_id: String::new(),
            size: meta.len(),
            origin: "published".into(),
            pinned: true,
        })?;
        let name = file
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok(ArtifactSource {
            artifact_id: sha.clone(),
            agent_addr: format!("{}:{}", self.cfg.p2p_advertise_host, self.cfg.p2p_port()),
            sha256: sha,
            size_bytes: meta.len(),
            ticket: String::new(), // le ticket est émis par le serveur
            kind: kind.to_string(),
            file_name: name,
        })
    }

    fn resolve(&self, sha256: &str) -> Result<Option<PathBuf>> {
        self.store.artifact_path(sha256)
    }
}
