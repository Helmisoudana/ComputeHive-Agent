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
    /// API HTTP du serveur ; vide : même hôte que le gRPC, port 8080 (modulith).
    /// En Docker Compose, définir explicitement http://HOTE:8081.
    #[arg(long, env = "AGENT_STORAGE_URL", default_value = "")]
    pub storage_url: String,
    /// Vérifie au démarrage que l'API checkpoints et son authentification répondent.
    #[arg(long, env = "AGENT_VALIDATE_STORAGE", default_value_t = true)]
    pub validate_storage: bool,
    /// Scripts des types prédéfinis (`mnist_train.py` pour MNIST_TRAIN).
    #[arg(long, env = "AGENT_SCRIPTS_DIR", default_value = "./scripts")]
    pub scripts_dir: PathBuf,
    #[arg(long, env = "AGENT_DATA_DIR", default_value = "./agent-data")]
    pub data_dir: PathBuf,
    #[arg(long, env = "AGENT_P2P_BIND", default_value = "0.0.0.0:7000")]
    pub p2p_bind: String,
    #[arg(long, env = "AGENT_P2P_HOST", default_value = "127.0.0.1")]
    pub p2p_advertise_host: String,
    #[arg(long, env = "AGENT_TICKET_SECRET", default_value = "change-me")]
    pub ticket_secret: String,
    #[arg(long, env = "AGENT_PYTHON", default_value = if cfg!(windows) { "python" } else { "python3" })]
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
    pub fn storage_base(&self) -> String {
        let explicit = self.storage_url.trim().trim_end_matches('/');
        if !explicit.is_empty() {
            return explicit.to_string();
        }

        // Le gRPC écoute sur 9090 ; le modulith expose HTTP sur 8080.
        // On ne force pas 8081 ici : ce port ne concerne que le déploiement séparé.
        let raw = self.server_url.trim().trim_end_matches('/');
        let (scheme, authority) = raw.split_once("://").unwrap_or(("http", raw));
        let authority = authority.split('/').next().unwrap_or(authority);

        // Prend en charge les noms DNS, IPv4 et IPv6 entre crochets.
        let host = if authority.starts_with('[') {
            authority
                .find(']')
                .map(|end| &authority[..=end])
                .unwrap_or(authority)
        } else if let Some((host, port)) = authority.rsplit_once(':') {
            if port.parse::<u16>().is_ok() {
                host
            } else {
                authority
            }
        } else {
            authority
        };

        format!("{scheme}://{host}:8080")
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    fn config(server_url: &str, storage_url: &str) -> Config {
        Config {
            server_url: server_url.into(),
            agents_token: String::new(),
            storage_url: storage_url.into(),
            validate_storage: false,
            scripts_dir: PathBuf::from("scripts"),
            data_dir: PathBuf::from("agent-data"),
            p2p_bind: "127.0.0.1:7000".into(),
            p2p_advertise_host: "127.0.0.1".into(),
            ticket_secret: "test-secret-0123456789abcdef0123456789".into(),
            python: "python3".into(),
            max_jobs: 1,
            cache_quota_gb: 50,
            min_free_gb: 0,
            stop_checkpoint_timeout_secs: 300,
        }
    }

    #[test]
    fn derives_modulith_storage_port() {
        assert_eq!(
            config("http://localhost:9090", "").storage_base(),
            "http://localhost:8080"
        );
    }

    #[test]
    fn derives_ipv6_storage_port() {
        assert_eq!(
            config("http://[::1]:9090", "").storage_base(),
            "http://[::1]:8080"
        );
    }

    #[test]
    fn explicit_storage_url_has_priority() {
        assert_eq!(
            config("http://localhost:9090", "http://server:8081/").storage_base(),
            "http://server:8081"
        );
    }
}
