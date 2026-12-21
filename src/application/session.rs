// ! Session gRPC avec reconnexion + rejeu de l'outbox.

use crate::application::context::AppContext;
use crate::application::use_cases::{handle_command, register_agent};
use crate::domain::ServerMsg;

use rand::Rng;

use std::{
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

use tokio::time::sleep;

use tracing::{info, warn};

pub async fn session_loop(ctx: Arc<AppContext>) {
    let mut backoff = 1u64;

    loop {
        // Une nouvelle tentative ne signifie pas encore
        // que l'agent est enregistré.
        ctx.registered.store(false, Ordering::Relaxed);

        let reg = register_agent::build_registration(&ctx);

        match ctx.server.connect(reg).await {
            Ok((tx, mut rx)) => {
                *ctx.tx.lock().unwrap() = Some(tx);

                *ctx.last_ack.lock().unwrap() = Instant::now();

                info!("session gRPC ouverte");

                while let Some(m) = rx.recv().await {
                    *ctx.last_ack.lock().unwrap() = Instant::now();

                    if matches!(&m, ServerMsg::Registered { .. }) {
                        ctx.registered.store(true, Ordering::Relaxed);

                        backoff = 1;

                        info!("agent enregistré auprès du serveur");
                    }

                    handle_command::execute(&ctx, m).await;
                }

                // Le flux est terminé.
                ctx.registered.store(false, Ordering::Relaxed);

                *ctx.tx.lock().unwrap() = None;

                warn!("session gRPC fermée");
            }

            Err(e) => {
                ctx.registered.store(false, Ordering::Relaxed);

                *ctx.tx.lock().unwrap() = None;

                warn!("connexion serveur impossible: {e:#}");
            }
        }

        // Backoff exponentiel avec jitter.
        let cap = ((ctx.lease_default_ms() / 2000).max(1) as u64).min(15);

        let jitter = rand::thread_rng().gen_range(0..500u64);

        sleep(Duration::from_millis(backoff * 1000 + jitter)).await;

        backoff = (backoff * 2).min(cap);
    }
}

/// Rejoue les messages non acquittés et purge périodiquement.
pub async fn outbox_loop(ctx: Arc<AppContext>) {
    let mut n = 0u64;

    loop {
        sleep(Duration::from_secs(5)).await;

        if ctx.is_connected() {
            ctx.flush_outbox();
        }

        n += 1;

        if n % 720 == 0 {
            let _ = ctx.store.outbox_purge(24 * 3600);
            let _ = ctx.store.commands_purge(24 * 3600);
        }
    }
}
