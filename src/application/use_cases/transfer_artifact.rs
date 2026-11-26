//! Téléchargement des sources (P2P) et envoi des checkpoints / résultats vers le sink.
use crate::application::context::AppContext;
use crate::application::ports::PushMeta;
use crate::domain::*;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc};

/// Récupère (et vérifie par hash) chaque source puis la place dans le répertoire du job.
pub async fn fetch_sources(ctx: &Arc<AppContext>, l: &LaunchJob, job_dir: &Path) -> Result<()> {
    for src in &l.sources {
        let cached = ctx
            .transfer
            .fetch(src, &l.job_id, l.attempt_id)
            .await
            .with_context(|| format!("téléchargement de {}", src.file_name))?;
        ctx.workspace.place_artifact(&cached, src, job_dir).await?;
    }
    Ok(())
}

/// Envoie `rel` (relatif au job) vers le sink. Retourne (sha256, taille, agent détenteur).
pub async fn upload(
    ctx: &Arc<AppContext>,
    sink: &Option<Sink>,
    jref: &JobRef,
    job_dir: &Path,
    rel: &str,
    kind: &str,
    artifact_id: String,
) -> Result<(String, u64, String)> {
    let sink = sink.as_ref().context("aucun sink fourni par le serveur")?;
    let full = ctx.workspace.resolve(job_dir, rel)?;
    let size = tokio::fs::metadata(&full).await?.len();
    let sha = ctx.artifacts.hash_file(&full).await?;
    ctx.transfer
        .push(
            sink,
            &full,
            &PushMeta {
                artifact_id,
                sha256: sha.clone(),
                size,
                kind: kind.to_string(),
                job_id: jref.job_id.clone(),
                attempt_id: jref.attempt_id,
                file_name: full
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            },
        )
        .await?;
    Ok((sha, size, sink.agent_id.clone()))
}
