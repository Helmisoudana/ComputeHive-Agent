#![allow(dead_code)]
//! Outils de test partagés : contexte applicatif réel sur répertoire temporaire + faux serveur gRPC.
pub mod mock_server;

use rust_agent::application::context::{AppContext, Ports};
use rust_agent::application::ports::MonitorPort;
use rust_agent::config::Config;
use rust_agent::infrastructure::checkpoint::checkpoint_manager::FsCheckpoints;
use rust_agent::infrastructure::grpc::grpc_client::GrpcServer;
use rust_agent::infrastructure::monitoring::cpu_monitor::SysMonitor;
use rust_agent::infrastructure::process::python_runner::PythonRunner;
use rust_agent::infrastructure::storage::artifact_cache::FsArtifacts;
use rust_agent::infrastructure::storage::filesystem::FsWorkspace;
use rust_agent::infrastructure::storage::http_storage::HttpStorage;
use rust_agent::infrastructure::storage::sqlite_repository::SqliteStore;
use std::{path::Path, sync::Arc};

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub fn test_config(dir: &Path, server_url: &str) -> Config {
    Config {
        server_url: server_url.to_string(),
        agents_token: "test-token".into(),
        storage_url: String::new(),
        validate_storage: false,
        scripts_dir: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts"),
        data_dir: dir.join("agent-data"),
        p2p_bind: format!("127.0.0.1:{}", free_port()),
        p2p_advertise_host: "127.0.0.1".into(),
        ticket_secret: "test-secret-0123456789abcdef0123456789".into(),
        python: if cfg!(windows) { "python" } else { "python3" }.into(),
        max_jobs: 1,
        cache_quota_gb: 50,
        min_free_gb: 0,
        stop_checkpoint_timeout_secs: 30,
    }
}

pub fn open_store(cfg: &Config) -> Arc<SqliteStore> {
    std::fs::create_dir_all(cfg.cache_dir()).unwrap();
    std::fs::create_dir_all(cfg.work_dir()).unwrap();
    Arc::new(SqliteStore::open(&cfg.db_path(), cfg.cache_dir()).unwrap())
}

/// AppContext câblé avec les vrais adaptateurs (sans session serveur).
pub async fn build_ctx(cfg: &Config) -> Arc<AppContext> {
    let store = open_store(cfg);
    let monitor = Arc::new(SysMonitor::new());
    let info = monitor.info().await;
    AppContext::new(
        cfg.clone(),
        "test-agent".into(),
        info,
        Ports {
            store: store.clone(),
            monitor,
            storage: Arc::new(
                HttpStorage::new(
                    cfg.storage_base(),
                    cfg.agents_token.clone(),
                    cfg.clone(),
                    store.clone(),
                )
                .unwrap(),
            ),
            runner: Arc::new(PythonRunner::new(cfg.python.clone())),
            workspace: Arc::new(FsWorkspace::new(cfg.work_dir())),
            checkpoints: Arc::new(FsCheckpoints::new(store.clone())),
            artifacts: Arc::new(FsArtifacts::new(cfg.clone(), store.clone())),
            server: Arc::new(GrpcServer::new(
                cfg.server_url.clone(),
                cfg.agents_token.clone(),
            )),
        },
    )
}
