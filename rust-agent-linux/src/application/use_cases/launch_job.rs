//! Lancement d'un job : idempotence, validation, admission (slots/GPU), puis supervision.

use crate::application::context::{AppContext, JobCtl, JobHandle};
use crate::application::use_cases::run_job;
use crate::domain::*;

use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::error;

pub async fn execute(ctx: &Arc<AppContext>, l: LaunchJob) {
    // Idempotence : commande déjà traitée => même ACK, sans relancer.
    if let Ok(Some(prev)) = ctx.store.command_result(&l.command_id) {
        let (ok, reason) = prev.split_once(':').unwrap_or(("false", "unknown"));

        ctx.durable(AgentMsg::CommandAck {
            command_id: l.command_id.clone(),
            accepted: ok == "true",
            reason: reason.to_string(),
        });

        return;
    }

    // Validation avant admission.
    if let Some(reason) = validate(ctx, &l) {
        ctx.ack(&l.command_id, "launch", false, reason);
        return;
    }

    let (ctl_tx, ctl_rx) = mpsc::channel(16);

    match admit(ctx, &l, ctl_tx) {
        Err(reason) => {
            ctx.ack(&l.command_id, "launch", false, &reason);
        }

        Ok(false) => {
            ctx.ack(&l.command_id, "launch", true, "already_running");
        }

        Ok(true) => {
            ctx.ack(&l.command_id, "launch", true, "");
            spawn_supervised(ctx, l, ctl_rx);
        }
    }
}

fn validate(ctx: &AppContext, l: &LaunchJob) -> Option<&'static str> {
    if safe_component(&l.job_id).is_err() {
        Some("bad_job_id")
    } else if l.is_user_job() && safe_rel(&l.entrypoint).is_err() {
        Some("bad_entrypoint")
    } else if l.is_user_job() && !l.files.iter().any(|f| f.role == FileRole::Code) {
        Some("no_code")
    } else if !l.is_user_job() && builtin_script(&ctx.cfg.scripts_dir, &l.job_type).is_none() {
        Some("unknown_job_type")
    } else if ctx.monitor.free_disk_bytes(&ctx.cfg.data_dir)
        < ctx.cfg.min_free_gb.saturating_mul(1_000_000_000)
    {
        Some("disk_insufficient")
    } else {
        None
    }
}

/// Script local d'un type prédéfini : `MNIST_TRAIN` -> `<scripts>/mnist_train.py`.
pub fn builtin_script(scripts_dir: &std::path::Path, job_type: &str) -> Option<std::path::PathBuf> {
    let name = safe_component(&job_type.to_ascii_lowercase()).ok()?;
    let path = scripts_dir.join(format!("{name}.py"));
    path.is_file().then_some(path)
}

/// Ok(true) = nouvelle tentative admise.
/// Ok(false) = même tentative déjà en cours.
pub fn admit(ctx: &AppContext, l: &LaunchJob, ctl: mpsc::Sender<JobCtl>) -> Result<bool, String> {
    let mut jobs = ctx.jobs.lock().unwrap();

    if let Some(h) = jobs.get(&l.job_id) {
        return if h.attempt_id == l.attempt_id {
            Ok(false)
        } else {
            Err("other_attempt_running".into())
        };
    }

    if jobs.len() >= ctx.cfg.max_jobs {
        return Err("busy".into());
    }

    if jobs
        .values()
        .any(|h| h.gpus.iter().any(|g| l.gpu_indices.contains(g)))
    {
        return Err("gpu_busy".into());
    }

    if ctx.info.gpus.is_empty() && !l.gpu_indices.is_empty() {
        return Err("no_gpu".into());
    }

    if l.gpu_indices
        .iter()
        .any(|g| !ctx.info.gpus.iter().any(|x| x.index == *g))
    {
        return Err("gpu_invalid".into());
    }

    jobs.insert(
        l.job_id.clone(),
        JobHandle {
            attempt_id: l.attempt_id,
            fencing_token: l.fencing_token,
            lease_ms: l.lease_ms,
            gpus: l.gpu_indices.clone(),
            ctl,
        },
    );

    Ok(true)
}

/// Le superviseur tourne dans sa propre tâche.
/// S'il panique, l'emplacement est libéré et la fin est annoncée.
fn spawn_supervised(ctx: &Arc<AppContext>, l: LaunchJob, ctl_rx: mpsc::Receiver<JobCtl>) {
    let me = ctx.clone();

    tokio::spawn(async move {
        let jref = JobRef {
            job_id: l.job_id.clone(),
            attempt_id: l.attempt_id,
            fencing_token: l.fencing_token,
        };

        let worker = tokio::spawn(run_job::run_job(me.clone(), l, ctl_rx));

        if let Err(e) = worker.await {
            error!("superviseur du job {} interrompu: {e}", jref.job_id);

            let _ = me.store.job_remove(&jref.job_id);

            me.release_job(&jref.job_id, jref.attempt_id);

            me.durable(AgentMsg::Finished {
                job: jref,
                status: "failed".into(),
                message: format!("superviseur interrompu: {e}"),
                accuracy: 0.0,
                last_checkpoint_epoch: 0,
                log_tail: String::new(),
            });
        }
    });
}
