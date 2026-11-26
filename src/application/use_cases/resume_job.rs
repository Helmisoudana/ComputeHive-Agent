//! Reprise depuis un checkpoint : jamais de reprise « à zéro » en silence.
use crate::application::context::AppContext;
use crate::domain::*;
use anyhow::{bail, Context, Result};
use std::{path::Path, sync::Arc};

pub async fn install(
    ctx: &Arc<AppContext>,
    l: &LaunchJob,
    resume: &ArtifactSource,
    job_dir: &Path,
) -> Result<()> {
    let cached = ctx
        .transfer
        .fetch(resume, &l.job_id, l.attempt_id)
        .await
        .context("téléchargement du checkpoint de reprise")?;
    // fetch() ne re-hache pas un fichier déjà en cache : on revérifie avant de reprendre dessus.
    if !ctx.checkpoints.verify(&cached, &resume.sha256).await? {
        bail!("checkpoint de reprise corrompu dans le cache (sha256 différent)");
    }
    ctx.workspace.install_resume(&cached, job_dir).await
}
