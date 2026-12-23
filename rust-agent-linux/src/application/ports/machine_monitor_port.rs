use crate::domain::{MachineInfo, Telemetry};
use async_trait::async_trait;
use std::path::Path;
#[async_trait]
pub trait MonitorPort: Send + Sync {
    async fn info(&self) -> MachineInfo;
    async fn telemetry(&self) -> Telemetry;
    fn free_disk_bytes(&self, path: &Path) -> u64;
    fn process_matches(&self, pid: u32, needle: &str) -> bool;
}
