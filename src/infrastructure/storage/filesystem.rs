//! Adaptateur WorkspacePort : répertoires de jobs sur disque.
use crate::application::ports::WorkspacePort;
use crate::domain::*;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub fn ensure_dir(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(path)?;
    Ok(path.to_path_buf())
}

/// Rend un fichier du cache non modifiable : un job qui a un hard link vers ce fichier
/// ne doit pas pouvoir corrompre silencieusement l'artefact partagé.
pub fn set_readonly(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut p = meta.permissions();
        p.set_readonly(true);
        let _ = std::fs::set_permissions(path, p);
    }
}

fn set_writable(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut p = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        let _ = std::fs::set_permissions(path, p);
    }
}

pub struct FsWorkspace {
    work_dir: PathBuf,
}

impl FsWorkspace {
    pub fn new(work_dir: PathBuf) -> Self {
        Self { work_dir }
    }

    fn attempt_dir(&self, job_id: &str, attempt_id: i64) -> Result<PathBuf> {
        Ok(self
            .work_dir
            .join(safe_component(job_id)?)
            .join(attempt_id.to_string()))
    }
}

/// Copie indépendante (jamais de lien) et modifiable par le job.
async fn copy_writable(src: &Path, dst: &Path) -> Result<()> {
    let _ = tokio::fs::remove_file(dst).await;
    tokio::fs::copy(src, dst).await?;
    set_writable(dst);
    Ok(())
}

#[async_trait]
impl WorkspacePort for FsWorkspace {
    async fn create_job_dir(&self, job_id: &str, attempt_id: i64) -> Result<PathBuf> {
        let dir = self.attempt_dir(job_id, attempt_id)?;
        tokio::fs::create_dir_all(dir.join("checkpoints")).await?;
        Ok(dir)
    }

    async fn place_artifact(
        &self,
        cached: &Path,
        src: &ArtifactSource,
        job_dir: &Path,
    ) -> Result<()> {
        let name = safe_file_name(&src.file_name)?;
        let is_dataset = src.kind == "dataset";
        let dest_dir = if is_dataset {
            job_dir.join("data")
        } else {
            job_dir.to_path_buf()
        };
        tokio::fs::create_dir_all(&dest_dir).await?;
        let lower = name.to_lowercase();
        if is_dataset
            && (lower.ends_with(".tar") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz"))
        {
            let st = Command::new("tar")
                .arg("-xf")
                .arg(cached)
                .arg("-C")
                .arg(&dest_dir)
                .arg("--no-same-owner")
                .status()
                .await
                .context("tar")?;
            if !st.success() {
                bail!("extraction de l'archive échouée");
            }
        } else if is_dataset {
            // Gros fichiers : hard link vers le cache (déjà en lecture seule), copie si impossible.
            let dst = dest_dir.join(&name);
            let _ = tokio::fs::remove_file(&dst).await;
            if tokio::fs::hard_link(cached, &dst).await.is_err() {
                copy_writable(cached, &dst).await?;
            }
        } else {
            // Scripts & co : copie indépendante, le job peut les modifier sans toucher au cache.
            copy_writable(cached, &dest_dir.join(&name)).await?;
        }
        Ok(())
    }

    async fn install_resume(&self, cached: &Path, job_dir: &Path) -> Result<()> {
        let dir = job_dir.join("checkpoints");
        tokio::fs::create_dir_all(&dir).await?;
        copy_writable(cached, &dir.join("latest.pth")).await
    }

    async fn write_job_config(&self, job_dir: &Path, l: &LaunchJob) -> Result<()> {
        let cfg = serde_json::json!({
            "job_id": l.job_id,
            "attempt_id": l.attempt_id,
            "total_epochs": l.total_epochs,
            "gpu_indices": l.gpu_indices,
            "dataset_dir": "data",
            "resume": l.resume.is_some(),
        });
        tokio::fs::write(job_dir.join("job.json"), serde_json::to_vec_pretty(&cfg)?).await?;
        Ok(())
    }

    fn resolve(&self, job_dir: &Path, rel: &str) -> Result<PathBuf> {
        safe_rel(rel)?;
        let full = job_dir
            .join(rel)
            .canonicalize()
            .context("fichier introuvable")?;
        let base = job_dir.canonicalize()?;
        if !full.starts_with(&base) {
            bail!("chemin hors du répertoire du job");
        }
        Ok(full)
    }

    async fn remove_file(&self, path: &Path) {
        let _ = tokio::fs::remove_file(path).await;
    }

    async fn remove_job_dir(&self, job_id: &str, attempt_id: i64) {
        if let Ok(dir) = self.attempt_dir(job_id, attempt_id) {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            // supprime le répertoire du job s'il est devenu vide
            let _ = tokio::fs::remove_dir(self.work_dir.join(job_id)).await;
        }
    }
}
