pub mod agent_runtime;
pub mod checkpoint;
pub mod grpc;
pub mod monitoring;
pub mod p2p;
pub mod process;
pub mod security;
pub mod storage;
// Icône de zone de notification : Linux uniquement (ksni / D-Bus).
#[cfg(target_os = "linux")]
pub mod tray;
#[cfg(not(target_os = "linux"))]
pub mod tray {
    use crate::application::context::AppContext;
    use std::sync::Arc;

    pub async fn run(_ctx: Arc<AppContext>) -> anyhow::Result<()> {
        tracing::info!("System Tray non disponible sur cet OS");
        Ok(())
    }
}
