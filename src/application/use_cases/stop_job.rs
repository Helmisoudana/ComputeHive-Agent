//! Arrêt d'un job, auto-fencing par lease, arrêt gracieux de l'agent.
use crate::application::context::{AppContext, JobCtl};
use crate::domain::StopJob;
use std::{sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::sleep};
use tracing::warn;

pub fn execute(ctx: &AppContext, s: StopJob) {
    let h = {
        let jobs = ctx.jobs.lock().unwrap();
        jobs.get(&s.job_id).map(|h| (h.attempt_id, h.ctl.clone()))
    };
    match h {
        None => ctx.ack(&s.command_id, "stop", true, "not_running"),
        Some((att, _)) if att != s.attempt_id => {
            if s.reason == "stale_attempt" {
                ctx.ack(&s.command_id, "stop", true, "other_attempt");
            } else {
                ctx.ack(&s.command_id, "stop", false, "attempt_mismatch");
            }
        }
        Some((_, ctl)) => {
            let _ = ctl.try_send(JobCtl::Stop {
                reason: s.reason.clone(),
                checkpoint_first: s.checkpoint_first,
            });
            ctx.ack(&s.command_id, "stop", true, "");
        }
    }
}

/// Jobs dont le lease a expiré : (job_id, canal de contrôle).
pub fn expired_jobs(ctx: &AppContext, elapsed_ms: i64) -> Vec<(String, mpsc::Sender<JobCtl>)> {
    let default_lease = ctx.lease_default_ms();
    ctx.jobs
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, h)| {
            let lease = if h.lease_ms > 0 {
                h.lease_ms
            } else {
                default_lease
            };
            elapsed_ms > lease
        })
        .map(|(id, h)| (id.clone(), h.ctl.clone()))
        .collect()
}

/// Auto-fencing : sans nouvelle du serveur pendant la durée du lease, on tue l'entraînement local
/// (le serveur a pu réassigner le job ailleurs).
pub async fn lease_loop(ctx: Arc<AppContext>) {
    loop {
        sleep(Duration::from_secs(1)).await;
        let elapsed = ctx.last_ack.lock().unwrap().elapsed().as_millis() as i64;
        for (id, ctl) in expired_jobs(&ctx, elapsed) {
            warn!("lease expiré pour le job {id} ({elapsed}ms sans serveur): auto-fencing");
            let _ = ctl.try_send(JobCtl::Fence);
        }
    }
}

/// Arrêt de l'agent : stoppe les jobs et attend (au plus `wait`) qu'ils aient annoncé leur fin.
pub async fn shutdown_all(ctx: &Arc<AppContext>, wait: Duration) {
    let ctls: Vec<mpsc::Sender<JobCtl>> = ctx
        .jobs
        .lock()
        .unwrap()
        .values()
        .map(|h| h.ctl.clone())
        .collect();
    for c in ctls {
        let _ = c
            .send(JobCtl::Stop {
                reason: "agent_shutdown".into(),
                checkpoint_first: false,
            })
            .await;
    }
    let deadline = tokio::time::Instant::now() + wait;
    while !ctx.jobs.lock().unwrap().is_empty() && tokio::time::Instant::now() < deadline {
        sleep(Duration::from_millis(100)).await;
    }
}
