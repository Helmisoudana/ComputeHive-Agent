//! Aiguillage des messages serveur vers les use cases.
use crate::application::context::AppContext;
use crate::application::use_cases::{launch_job, register_agent, save_checkpoint, stop_job};
use crate::domain::ServerMsg;
use std::sync::Arc;

pub async fn execute(ctx: &Arc<AppContext>, m: ServerMsg) {
    match m {
        ServerMsg::Registered {
            heartbeat_interval_ms,
            lease_ms,
        } => register_agent::on_registered(ctx, heartbeat_interval_ms, lease_ms),
        ServerMsg::Ack(id) => {
            let _ = ctx.store.outbox_ack(&id);
        }
        ServerMsg::Launch(l) => launch_job::execute(ctx, l).await,
        ServerMsg::Stop(s) => stop_job::execute(ctx, s),
        ServerMsg::Checkpoint(t) => save_checkpoint::request(ctx, t),
    }
}
