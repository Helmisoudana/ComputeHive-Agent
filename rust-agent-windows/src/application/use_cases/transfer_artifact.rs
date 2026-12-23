//! Téléchargement des fichiers CODE / DATASET d'un job utilisateur.
use crate::application::context::AppContext;
use crate::domain::*;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc};

pub async fn fetch_files(ctx: &Arc<AppContext>, l: &LaunchJob, job_dir: &Path) -> Result<()> {
    for file in &l.files {
        let cached = ctx
            .storage
            .fetch_file(file, &l.job_id)
            .await
            .with_context(|| format!("téléchargement de {}", file.name))?;
        ctx.workspace
            .unpack(&cached, file, job_dir)
            .await
            .with_context(|| format!("extraction de {}", file.name))?;
    }
    Ok(())
}
