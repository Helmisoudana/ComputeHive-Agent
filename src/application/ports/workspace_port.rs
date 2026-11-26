use crate::domain::{ArtifactSource, LaunchJob};
use anyhow::Result;
use async_trait::async_trait;
use std::path::{Path, PathBuf};

/// Répertoires de travail des jobs (système de fichiers).
#[async_trait]
pub trait WorkspacePort: Send + Sync {
    /// Crée `<work>/<job>/<attempt>/checkpoints` et le renvoie (job_id validé).
    async fn create_job_dir(&self, job_id: &str, attempt_id: i64) -> Result<PathBuf>;
    /// Place un artefact du cache dans le répertoire du job (script, dataset, archive).
    async fn place_artifact(
        &self,
        cached: &Path,
        src: &ArtifactSource,
        job_dir: &Path,
    ) -> Result<()>;
    /// Installe le checkpoint de reprise en `checkpoints/latest.pth`.
    async fn install_resume(&self, cached: &Path, job_dir: &Path) -> Result<()>;
    async fn write_job_config(&self, job_dir: &Path, l: &LaunchJob) -> Result<()>;
    /// Résout `rel` dans `job_dir` en refusant toute sortie du répertoire (symlinks inclus).
    fn resolve(&self, job_dir: &Path, rel: &str) -> Result<PathBuf>;
    async fn remove_file(&self, path: &Path);
    async fn remove_job_dir(&self, job_id: &str, attempt_id: i64);
}
