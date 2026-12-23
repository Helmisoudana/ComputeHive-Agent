use super::gpu::GpuInfo;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineInfo {
    pub hostname: String,
    pub os: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub total_ram_bytes: u64,
    pub gpus: Vec<GpuInfo>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Telemetry {
    pub cpu_usage: f32,
    pub ram_used: u64,
    pub ram_available: u64,
    pub gpu_usage: Vec<f32>,
    pub gpu_mem_used: Vec<u64>,
    #[serde(default)]
    pub gpu_temp: Vec<i32>,
}
