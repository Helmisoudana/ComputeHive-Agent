use crate::domain::{JobFile, Resume};
use anyhow::Result;
use async_trait::async_trait;
use std::path::{Path, PathBuf};

/// API HTTP du serveur : dépôt des checkpoints, téléchargement des checkpoints et des fichiers.
#[async_trait]
pub trait StoragePort: Send + Sync {
    /// Applique l'URL HTTP annoncée par le serveur au Register, si la config locale ne la surcharge pas.
    fn set_base_url(&self, _url: &str) -> Result<()> {
        Ok(())
    }

    /// Vérifie l'endpoint après réception de l'URL définitive du serveur.
    async fn validate_endpoint(&self) -> Result<()> {
        Ok(())
    }

    /// Dépose un checkpoint sous `key` ; le serveur vérifie le sha256 annoncé.
    async fn upload_checkpoint(
        &self,
        key: &str,
        path: &Path,
        sha256: &str,
        size: u64,
    ) -> Result<()>;
    /// Dépose le résultat final sous sa clé SHA-256 dans /api/files/{sha256}.
    async fn upload_result(&self, path: &Path, sha256: &str, size: u64) -> Result<()>;
    /// Télécharge (et vérifie) le checkpoint de reprise ; renvoie le chemin en cache.
    async fn fetch_checkpoint(&self, resume: &Resume, job_id: &str) -> Result<PathBuf>;
    /// Télécharge (et vérifie) un fichier CODE ou DATASET, avec reprise par Range.
    async fn fetch_file(&self, file: &JobFile, job_id: &str) -> Result<PathBuf>;
}
