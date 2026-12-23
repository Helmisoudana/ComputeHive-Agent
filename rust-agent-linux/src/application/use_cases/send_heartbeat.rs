use crate::application::context::AppContext;
use crate::application::use_cases::collect_telemetry;
use crate::domain::AgentMsg;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use tokio::time::sleep;

pub async fn execute(ctx: &AppContext) {
    let telemetry = collect_telemetry::execute(ctx).await;
    ctx.volatile(AgentMsg::Heartbeat {
        telemetry,
        active_jobs: ctx.active_refs(),
    });
}

/// L'intervalle est relu à chaque tick : un `Registered` du serveur s'applique immédiatement
/// (avant, la boucle finissait de dormir l'ancien intervalle de 5 s).
pub async fn run_loop(ctx: Arc<AppContext>) {
    let mut last = std::time::Instant::now();
    loop {
        sleep(Duration::from_millis(250)).await;
        let interval = Duration::from_millis(ctx.hb_ms.load(Ordering::Relaxed).max(1000) as u64);
        if ctx.is_connected() && last.elapsed() >= interval {
            last = std::time::Instant::now();
            execute(&ctx).await;
        }
    }
}
