//! Enregistrement auprès du serveur : `Register` est TOUJOURS le premier message de la session.
use crate::application::context::AppContext;
use crate::domain::*;
use std::sync::{atomic::Ordering, Arc};
use tracing::info;


pub fn build_registration(ctx: &AppContext) -> Envelope {
    Envelope::new(AgentMsg::Register {
        agent_id: ctx.agent_id.clone(),
        info: ctx.info.clone(),
        p2p_host: ctx.cfg.p2p_advertise_host.clone(),
        p2p_port: ctx.cfg.p2p_port(),
        active_jobs: ctx.active_refs(),
    })
}


/// Le serveur a accepté la session : on applique ses paramètres et on rejoue l'outbox.
pub fn on_registered(ctx: &Arc<AppContext>, heartbeat_interval_ms: i64, lease_ms: i64) {
    if heartbeat_interval_ms > 0 {
        ctx.hb_ms.store(heartbeat_interval_ms, Ordering::Relaxed);
    }
    if lease_ms > 0 {
        ctx.lease_ms.store(lease_ms, Ordering::Relaxed);
    }
    info!("enregistré (heartbeat={heartbeat_interval_ms}ms, lease={lease_ms}ms)");
    ctx.flush_outbox();
}
