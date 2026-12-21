#[derive(Clone, Debug, Default)]
pub struct TrayState {
    pub connected: bool,
    pub registered: bool,

    pub cpu_usage: f32,

    pub ram_used: u64,
    pub ram_total: u64,

    pub gpu_usage: f32,
    pub gpu_available: bool,

    pub active_jobs: usize,

    pub server_url: String,
}

impl TrayState {
    pub fn connection_label(&self) -> &'static str {
        if self.registered {
            "Connected"
        } else if self.connected {
            "Registering..."
        } else {
            "Disconnected"
        }
    }

    pub fn ram_used_mb(&self) -> u64 {
        self.ram_used / (1024 * 1024)
    }

    pub fn ram_total_mb(&self) -> u64 {
        self.ram_total / (1024 * 1024)
    }
}
