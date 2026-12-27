//! Checkpoints : demande à la volée, et réplication vers le sink avant annonce au serveur.
use crate::application::context::{AppContext, JobCtl};
use crate::application::ports::JobRecord;
use crate::domain::*;
use anyhow::Result;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc, Mutex,
    },
};
use tracing::warn;

/// `TriggerCheckpoint` du serveur.
pub fn request(ctx: &AppContext, t: TriggerCheckpoint) {
    let h = {
        let jobs = ctx.jobs.lock().unwrap();
        jobs.get(&t.job_id).map(|h| (h.attempt_id, h.ctl.clone()))
    };
    match h {
        Some((att, ctl)) if att == t.attempt_id => {
            let _ = ctl.try_send(JobCtl::Checkpoint);
            ctx.ack(&t.command_id, "checkpoint", true, "");
        }
        _ => ctx.ack(&t.command_id, "checkpoint", false, "job_not_running"),
    }
}

/// Dépose le checkpoint sur le serveur, puis l'annonce (`CheckpointSaved`). Le serveur n'en accepte
/// qu'un par epoch, strictement croissant. Conserve les 2 derniers fichiers en local.
#[allow(clippy::too_many_arguments)]
pub async fn replicate(
    ctx: &Arc<AppContext>,
    jref: &JobRef,
    job_dir: &Path,
    epoch: i32,
    rel: &str,
    local: &Arc<Mutex<VecDeque<PathBuf>>>,
    last_epoch: &Arc<AtomicI32>,
    mut rec: JobRecord,
) -> Result<()> {
    if epoch < 1 || epoch <= last_epoch.load(Ordering::SeqCst) {
        warn!(
            "checkpoint epoch={epoch} ignoré : le serveur attend une epoch nouvelle, à partir de 1"
        );
        return Ok(());
    }
    let full = ctx.workspace.resolve(job_dir, rel)?;
    let size = tokio::fs::metadata(&full).await?.len();
    let sha = ctx.artifacts.hash_file(&full).await?;
    let key = format!(
        "{}/attempts/{}/epochs/{epoch}",
        jref.job_id, jref.attempt_id
    );
    ctx.storage
        .upload_checkpoint(&key, &full, &sha, size)
        .await?;
    if !ctx.durable(AgentMsg::CheckpointSaved {
        job: jref.clone(),
        epoch,
        storage_key: key,
        sha256: sha.clone(),
        size_bytes: size,
    }) {
        anyhow::bail!(
            "checkpoint epoch {epoch} déposé sur HTTP mais impossible de persister son annonce dans l'outbox"
        );
    }
    last_epoch.store(epoch, Ordering::SeqCst);
    rec.epoch = epoch;
    rec.checkpoint_sha = Some(sha);
    let _ = ctx.store.job_save(&rec);

    let to_delete = {
        let mut q = local.lock().unwrap();
        if !q.contains(&full) {
            q.push_back(full);
        }
        if q.len() > 2 {
            q.pop_front()
        } else {
            None
        }
    };
    if let Some(p) = to_delete {
        ctx.workspace.remove_file(&p).await;
    }
    Ok(())
}
