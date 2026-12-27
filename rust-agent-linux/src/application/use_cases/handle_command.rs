use crate::application::context::AppContext;
use crate::application::use_cases::{launch_job, register_agent, save_checkpoint, stop_job};
use crate::domain::ServerMsg;
use std::sync::Arc;

pub async fn execute(ctx: &Arc<AppContext>, message: ServerMsg) {
    match message {
        ServerMsg::Registered {
            heartbeat_interval_ms,
            lease_ms,
            storage_url,
        } => {
            // AGENT_STORAGE_URL explicite reste prioritaire ; sinon on applique l'URL fournie par le serveur.
            if ctx.cfg.storage_url.trim().is_empty() && !storage_url.trim().is_empty() {
                if let Err(e) = ctx.storage.set_base_url(&storage_url) {
                    tracing::error!("URL storage fournie par le serveur invalide: {e:#}");
                    return;
                }
            }
            if ctx.cfg.validate_storage {
                match ctx.storage.validate_endpoint().await {
                    Ok(()) => tracing::info!("API stockage et authentification validées"),
                    Err(e) => tracing::warn!("prévalidation stockage échouée (les opérations de stockage pourront être retentées) : {e:#}"),
                }
            }
            register_agent::on_registered(ctx, heartbeat_interval_ms, lease_ms);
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

        // Le serveur a réglé ce message : il sort de l'outbox.
        ServerMsg::Ack(message_id) => {
            if let Err(e) = ctx.store.outbox_ack(&message_id) {
                tracing::error!("outbox_ack: {e:#}");
            }
        }
    }
}
