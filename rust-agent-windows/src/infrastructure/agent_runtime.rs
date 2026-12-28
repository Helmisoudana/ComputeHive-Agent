//! Racine de composition : instancie les adaptateurs,
//! les injecte dans AppContext et lance les tâches de fond.

use crate::application::context::{AppContext, Ports};
use crate::application::ports::*;
use crate::application::session::{outbox_loop, session_loop};
use crate::application::use_cases::{recover_jobs, send_heartbeat, stop_job};

use crate::config::Config;

use crate::infrastructure::checkpoint::checkpoint_manager::FsCheckpoints;
use crate::infrastructure::grpc::grpc_client::GrpcServer;
use crate::infrastructure::monitoring::cpu_monitor::SysMonitor;
use crate::infrastructure::p2p::transfer::P2p;
use crate::infrastructure::process::python_runner::PythonRunner;
use crate::infrastructure::security::credentials::validate_secret;
use crate::infrastructure::storage::artifact_cache::FsArtifacts;
use crate::infrastructure::storage::filesystem::FsWorkspace;
use crate::infrastructure::storage::http_storage::HttpStorage;
use crate::infrastructure::storage::sqlite_repository::SqliteStore;
use crate::infrastructure::tray;

use anyhow::{bail, Result};

use std::{path::Path, sync::Arc, time::Duration};

use tracing::{error, info, warn};

fn load_identity(dir: &Path) -> Result<String> {
    let p = dir.join("agent_id");

    if let Ok(s) = std::fs::read_to_string(&p) {
        let s = s.trim().to_string();

        if !s.is_empty() {
            return Ok(s);
        }
    }

    let id = uuid::Uuid::new_v4().to_string();

    std::fs::write(&p, &id)?;

    Ok(id)
}

fn open_store(cfg: &Config) -> Result<Arc<SqliteStore>> {
    std::fs::create_dir_all(cfg.cache_dir())?;
    std::fs::create_dir_all(cfg.work_dir())?;

    Ok(Arc::new(SqliteStore::open(
        &cfg.db_path(),
        cfg.cache_dir(),
    )?))
}

/// Attend un signal d'arrêt.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};

        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }

            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }

    // Équivalents Windows de SIGTERM : fermeture de la console, Ctrl+Break, arrêt du PC.
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};

        match (ctrl_close(), ctrl_break(), ctrl_shutdown()) {
            (Ok(mut close), Ok(mut brk), Ok(mut shutdown)) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = close.recv() => {}
                    _ = brk.recv() => {}
                    _ = shutdown.recv() => {}
                }
            }

            _ => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
}

pub async fn run(cfg: Config) -> Result<()> {
    if !validate_secret(&cfg.ticket_secret) {
        bail!("AGENT_TICKET_SECRET ne doit pas être vide");
    }

    if cfg.ticket_secret == "change-me" {
        warn!(
            "AGENT_TICKET_SECRET utilise la valeur par défaut : change-me ; à remplacer si le P2P authentifié est activé"
        );
    }

    if cfg.p2p_advertise_host == "127.0.0.1" || cfg.p2p_advertise_host == "localhost" {
        warn!(
            "AGENT_P2P_HOST annonce une adresse loopback ; les autres agents ne pourront pas joindre ce worker à distance"
        );
    }

    std::fs::create_dir_all(&cfg.data_dir)?;

    let store = open_store(&cfg)?;

    let agent_id = load_identity(&cfg.data_dir)?;

    let monitor = Arc::new(SysMonitor::new());

    let info = monitor.info().await;

    let storage = Arc::new(HttpStorage::new(
        cfg.storage_base(),
        cfg.agents_token.clone(),
        cfg.clone(),
        store.clone(),
    )?);

    if cfg.validate_storage {
        info!("la validation de l'API stockage sera faite après Register, une fois l'URL annoncée par le serveur appliquée");
    }

    let p2p = Arc::new(P2p::new(cfg.clone(), store.clone()));

    let ports = Ports {
        store: store.clone(),

        monitor,

        storage,

        runner: Arc::new(PythonRunner::new(cfg.python.clone())),

        workspace: Arc::new(FsWorkspace::new(cfg.work_dir())),

        checkpoints: Arc::new(FsCheckpoints::new(store.clone())),

        artifacts: Arc::new(FsArtifacts::new(cfg.clone(), store.clone())),

        server: Arc::new(GrpcServer::new(
            cfg.server_url.clone(),
            cfg.agents_token.clone(),
        )),
    };

    let ctx = AppContext::new(cfg.clone(), agent_id.clone(), info, ports);

    info!("agent {agent_id} démarré");

    // Récupération des jobs précédemment actifs.
    recover_jobs::execute(&ctx).await;

    // Serveur P2P indispensable.
    let mut p2p_task = tokio::spawn({
        let p2p = p2p.clone();

        async move { p2p.listen().await }
    });

    // Heartbeat vers le serveur.
    tokio::spawn(send_heartbeat::run_loop(ctx.clone()));

    // Surveillance des leases.
    tokio::spawn(stop_job::lease_loop(ctx.clone()));

    // Rejeu de l'outbox.
    tokio::spawn(outbox_loop(ctx.clone()));

    // Icône de la barre système.
    let tray_task = tokio::spawn({
        let tray_ctx = ctx.clone();

        async move {
            if let Err(e) = tray::run(tray_ctx).await {
                error!("System Tray error: {e:#}");
            }
        }
    });

    tokio::select! {
        _ = session_loop(ctx.clone()) => {}

        r = &mut p2p_task => {
            match r {
                Ok(Err(e)) => {
                    error!("P2P arrêté: {e:#}");
                }

                Ok(Ok(())) => {
                    error!("P2P arrêté");
                }

                Err(e) => {
                    error!("tâche P2P interrompue: {e}");
                }
            }

            bail!(
                "le serveur P2P s'est arrêté (port {} déjà utilisé ?)",
                cfg.p2p_bind
            );
        }

        _ = shutdown_signal() => {
            info!("arrêt demandé, arrêt des jobs locaux");

            stop_job::shutdown_all(
                &ctx,
                Duration::from_secs(10),
            ).await;

            // Arrêt de la tâche Tray.
            tray_task.abort();

            info!("ComputeHive Agent arrêté");
        }
    }

    Ok(())
}

// ----------------------------------------------------------------
// CLI locale
// ----------------------------------------------------------------

pub async fn status(cfg: Config) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)?;

    if cfg.agents_token.trim().is_empty() {
        bail!("COMPUTEHIVE_AGENTS_TOKEN ne doit pas être vide");
    }

    let store = open_store(&cfg)?;

    let id = load_identity(&cfg.data_dir)?;

    let info = SysMonitor::new().info().await;

    println!("agent_id : {id}");

    println!("machine  : {}", serde_json::to_string_pretty(&info)?);

    println!("jobs     : {}", store.jobs_all()?.len());

    println!("artefacts: {}", store.artifacts_list()?.len());

    Ok(())
}

pub async fn list_jobs(cfg: Config) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)?;

    let store = open_store(&cfg)?;

    for j in store.jobs_all()? {
        println!(
            "{} attempt={} token={} status={} epoch={} step={} pid={:?}",
            j.job_id, j.attempt_id, j.fencing_token, j.status, j.epoch, j.step, j.pid
        );
    }

    Ok(())
}

pub async fn list_artifacts(cfg: Config) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)?;

    let store = open_store(&cfg)?;

    for a in store.artifacts_list()? {
        println!("{}", serde_json::to_string(&a)?);
    }

    Ok(())
}

pub async fn publish(cfg: Config, file: std::path::PathBuf, kind: String) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)?;

    let store = open_store(&cfg)?;

    let artifacts = FsArtifacts::new(cfg.clone(), store.clone());

    let src = ArtifactPort::publish(&artifacts, &file, &kind).await?;

    println!("{}", serde_json::to_string_pretty(&src)?);

    Ok(())
}
