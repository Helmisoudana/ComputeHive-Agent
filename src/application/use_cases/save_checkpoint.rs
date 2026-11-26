//! Checkpoints : demande à la volée, et réplication vers le sink avant annonce au serveur.
use crate::application::context::{AppContext, JobCtl};
use crate::application::ports::JobRecord;
use crate::application::use_cases::transfer_artifact;
use crate::domain::*;
use anyhow::Result;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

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

/// Réplique le checkpoint ; `CheckpointSaved` n'est annoncé qu'une fois le sink confirmé
/// (hash vérifié côté sink). Conserve seulement les 2 derniers fichiers en local.
#[allow(clippy::too_many_arguments)]
pub async fn replicate(
    ctx: &Arc<AppContext>,
    sink: &Option<Sink>,
    jref: &JobRef,
    job_dir: &Path,
    epoch: i32,
    step: i64,
    rel: &str,
    local: &Arc<Mutex<VecDeque<PathBuf>>>,
    mut rec: JobRecord,
) -> Result<()> {
    let artifact_id = format!("{}-{}-{}", jref.job_id, jref.attempt_id, step);
    let (sha, size, holder) = transfer_artifact::upload(
        ctx,
        sink,
        jref,
        job_dir,
        rel,
        "checkpoint",
        artifact_id.clone(),
    )
    .await?;
    ctx.durable(AgentMsg::CheckpointSaved {
        job: jref.clone(),
        epoch,
        step,
        artifact_id,
        sha256: sha.clone(),
        size_bytes: size,
        holder_agent_id: holder,
    });
    rec.epoch = epoch;
    rec.step = step;
    rec.checkpoint_sha = Some(sha);
    let _ = ctx.store.job_save(&rec);

    let full = ctx.workspace.resolve(job_dir, rel)?;
    let to_delete = {
        let mut q = local.lock().unwrap();
        q.push_back(full);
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
