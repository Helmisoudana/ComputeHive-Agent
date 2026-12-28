//! Adaptateur WorkspacePort : répertoires de jobs sur disque.
use crate::application::ports::WorkspacePort;
use crate::domain::*;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use std::path::{Path, PathBuf};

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

/// Windows peut refuser de supprimer un fichier en lecture seule : on retire l'attribut avant.
/// Sous Unix il ne faut rien changer (la suppression dépend du répertoire).
pub fn clear_readonly_tree(path: &Path) {
    if !cfg!(windows) {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            clear_readonly_tree(&e.path());
        }
    } else if meta.is_file() {
        set_writable(path);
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

/// Extraction sûre : aucune entrée ne peut sortir de `dest`, les liens symboliques sont refusés.
fn unzip(archive: &Path, dest: &Path, read_only: bool) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).context("zip illisible")?;
    std::fs::create_dir_all(dest)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            bail!("chemin interdit dans le zip : {}", entry.name());
        };
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            bail!("lien symbolique interdit dans le zip : {}", entry.name());
        }
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut file)?;
        if read_only {
            set_readonly(&out);
        }
    }
    Ok(())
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

    async fn install_script(&self, script: &Path, job_dir: &Path) -> Result<PathBuf> {
        let name = script.file_name().context("nom de script")?;
        copy_writable(script, &job_dir.join(name)).await?;
        Ok(PathBuf::from(name))
    }

    async fn unpack(&self, zip: &Path, file: &JobFile, job_dir: &Path) -> Result<()> {
        let (dest, read_only) = match file.role {
            FileRole::Code => (job_dir.join("code"), false),
            FileRole::Dataset => (job_dir.join("data").join(safe_component(&file.name)?), true),
        };
        let zip = zip.to_path_buf();
        tokio::task::spawn_blocking(move || unzip(&zip, &dest, read_only)).await?
    }

    async fn install_resume(&self, cached: &Path, job_dir: &Path) -> Result<()> {
        let dir = job_dir.join("checkpoints");
        tokio::fs::create_dir_all(&dir).await?;
        copy_writable(cached, &dir.join("latest.pth")).await
    }

    async fn write_job_config(&self, job_dir: &Path, l: &LaunchJob) -> Result<()> {
        // Job utilisateur : sa config est écrite telle quelle.
        let bytes = if l.is_user_job() {
            if l.config_json.trim().is_empty() {
                b"{}".to_vec()
            } else {
                l.config_json.clone().into_bytes()
            }
        } else {
            serde_json::to_vec_pretty(&serde_json::json!({
                "job_id": l.job_id,
                "attempt_id": l.attempt_id,
                "total_epochs": l.total_epochs,
                "epochs": l.total_epochs,
                "learning_rate": l.learning_rate,
                "batch_size": l.batch_size,
                "gpu_indices": l.gpu_indices,
                "dataset_dir": "data",
                "resume": l.resume.is_some(),
            }))?
        };
        tokio::fs::write(job_dir.join("job.json"), bytes).await?;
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
            clear_readonly_tree(&dir);
            let _ = tokio::fs::remove_dir_all(&dir).await;
            // supprime le répertoire du job s'il est devenu vide
            let _ = tokio::fs::remove_dir(self.work_dir.join(job_id)).await;
        }
    }
}
