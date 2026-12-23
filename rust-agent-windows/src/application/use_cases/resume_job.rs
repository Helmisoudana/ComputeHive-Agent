//! Reprise depuis un checkpoint : jamais de reprise « à zéro » en silence.
use crate::application::context::AppContext;
use crate::domain::*;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc};

pub async fn install(
    ctx: &Arc<AppContext>,
    l: &LaunchJob,
    resume: &Resume,
    job_dir: &Path,
) -> Result<()> {
    let cached = ctx
        .storage
        .fetch_checkpoint(resume, &l.job_id)
        .await
        .context("téléchargement du checkpoint de reprise")?;
    ctx.workspace.install_resume(&cached, job_dir).await
}
