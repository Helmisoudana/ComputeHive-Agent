
use crate::application::context::AppContext;
use crate::application::use_cases::{
    launch_job,
    register_agent,
    save_checkpoint,
    stop_job,
};
use crate::domain::ServerMsg;
use std::sync::Arc;

pub async fn execute(
    ctx: &Arc<AppContext>,
    message: ServerMsg,
) {
    match message {
        ServerMsg::Registered {
            heartbeat_interval_ms,
            lease_ms,
        } => {
            register_agent::on_registered(
                ctx,
                heartbeat_interval_ms,
                lease_ms,
            );
        }

        ServerMsg::Launch(job) => {
            launch_job::execute(ctx, job).await;
        }

        ServerMsg::Stop(job) => {
            stop_job::execute(ctx, job);
        }

        ServerMsg::Checkpoint(checkpoint) => {
            save_checkpoint::request(ctx, checkpoint);
        }

        // Aucun ACK serveur dans le contrat v1.
        ServerMsg::Ack(_) => {
            tracing::warn!(
                "Ancien message ACK serveur ignoré"
            );
        }
    }
}
