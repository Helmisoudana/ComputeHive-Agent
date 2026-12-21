use std::path::PathBuf;

#[derive(Clone, Debug, clap::Args)]
pub struct Config {
    #[arg(
        long,
        env = "AGENT_SERVER_URL",
        default_value = "http://127.0.0.1:9090"
    )]
    pub server_url: String,
    #[arg(
        long,
        env = "COMPUTEHIVE_AGENTS_TOKEN",
        default_value = "",
        hide_env_values = true
    )]
    pub agents_token: String,
    #[arg(long, env = "AGENT_DATA_DIR", default_value = "./agent-data")]
    pub data_dir: PathBuf,
    #[arg(long, env = "AGENT_P2P_BIND", default_value = "0.0.0.0:7000")]
    pub p2p_bind: String,
    #[arg(long, env = "AGENT_P2P_HOST", default_value = "127.0.0.1")]
    pub p2p_advertise_host: String,
    #[arg(long, env = "AGENT_TICKET_SECRET", default_value = "change-me")]
    pub ticket_secret: String,
    #[arg(long, env = "AGENT_PYTHON", default_value = "python3")]
    pub python: String,
    #[arg(long, env = "AGENT_MAX_JOBS", default_value_t = 1)]
    pub max_jobs: usize,
    #[arg(long, env = "AGENT_CACHE_QUOTA_GB", default_value_t = 50)]
    pub cache_quota_gb: u64,
    #[arg(long, env = "AGENT_MIN_FREE_GB", default_value_t = 2)]
    pub min_free_gb: u64,
    #[arg(long, env = "AGENT_STOP_CKPT_TIMEOUT", default_value_t = 300)]
    pub stop_checkpoint_timeout_secs: u64,
}

impl Config {
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }
    pub fn work_dir(&self) -> PathBuf {
        self.data_dir.join("work")
    }
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("agent.db")
    }
    pub fn p2p_port(&self) -> u32 {
        self.p2p_bind
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(7000)
    }
}
