//! Redémarrage : tue les anciens processus, déclare les tentatives interrompues, ne relance rien.
use crate::application::context::AppContext;
use crate::domain::*;
use std::sync::Arc;
use tracing::warn;

pub async fn execute(ctx: &Arc<AppContext>) {
    let jobs = match ctx.store.jobs_all() {
        Ok(j) => j,
        Err(e) => {
            warn!("recovery: {e:#}");
            return;
        }
    };
    for r in jobs {
        if let Some(pid) = r.pid {
            if ctx.monitor.process_matches(pid, &r.job_id) {
                warn!(
                    "recovery: arrêt de l'ancien processus {pid} du job {}",
                    r.job_id
                );
                ctx.runner.kill_tree(pid);
            }
        }
        ctx.durable(AgentMsg::Finished {
            job: JobRef {
                job_id: r.job_id.clone(),
                attempt_id: r.attempt_id,
                fencing_token: r.fencing_token,
            },
            status: "interrupted".into(),
            message: "agent redémarré".into(),
            accuracy: 0.0,
            last_checkpoint_epoch: r.epoch,
            log_tail: String::new(),
            result_key: String::new(),
            result_sha256: String::new(),
            result_size_bytes: 0,
        });
        ctx.workspace.remove_job_dir(&r.job_id, r.attempt_id).await;
        let _ = ctx.store.job_remove(&r.job_id);
    }
}
