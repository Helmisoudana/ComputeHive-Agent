use crate::application::context::AppContext;
use crate::domain::Telemetry;

pub async fn execute(ctx: &AppContext) -> Telemetry {
    ctx.monitor.telemetry().await
}
