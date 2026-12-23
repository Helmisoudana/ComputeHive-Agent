pub mod tray_manager;
pub mod tray_state;

use crate::application::context::AppContext;
use crate::infrastructure::tray::{tray_manager::ComputeHiveTray, tray_state::TrayState};

use anyhow::Result;
use ksni::TrayMethods;
use std::sync::Arc;
use tokio::time::{sleep, Duration};
use tracing::{error, info};

pub async fn run(ctx: Arc<AppContext>) -> Result<()> {
    let initial_state = TrayState {
        connected: ctx.is_connected(),
        registered: ctx.is_registered(),
        server_url: ctx.cfg.server_url.clone(),
        ram_total: ctx.info.total_ram_bytes,
        ..Default::default()
    };

    let tray = ComputeHiveTray {
        state: initial_state,
    };

    // Démarrage du service System Tray KDE.
    let handle = tray
        .spawn()
        .await
        .map_err(|e| anyhow::anyhow!("Impossible de démarrer la System Tray: {e}"))?;

    info!("ComputeHive System Tray démarrée");

    loop {
        let telemetry = ctx.monitor.telemetry().await;

        let gpu_available = !telemetry.gpu_usage.is_empty();

        let gpu_usage = telemetry.gpu_usage.first().copied().unwrap_or(0.0);

        let state = TrayState {
            connected: ctx.is_connected(),
            registered: ctx.is_registered(),

            cpu_usage: telemetry.cpu_usage,

            ram_used: telemetry.ram_used,
            ram_total: ctx.info.total_ram_bytes,

            gpu_usage,
            gpu_available,

            active_jobs: ctx.active_refs().len(),

            server_url: ctx.cfg.server_url.clone(),
        };

        // Mise à jour de l'icône et du menu.
        if handle
            .update(|tray| {
                tray.state = state;
            })
            .await
            .is_none()
        {
            error!("Le service System Tray a été arrêté");
            break;
        }

        sleep(Duration::from_secs(3)).await;
    }

    Ok(())
}
