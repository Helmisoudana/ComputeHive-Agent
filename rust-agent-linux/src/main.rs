use anyhow::Result;
use clap::{Parser, Subcommand};
use rust_agent::config::Config;
use rust_agent::infrastructure::agent_runtime as agent;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "agent", about = "Agent distribué (Worker + Source)")]
struct Cli {
    #[command(flatten)]
    cfg: Config,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Run,
    Status,
    Jobs,
    Artifacts,
    Publish {
        file: PathBuf,
        #[arg(long, default_value = "script")]
        kind: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    // Charger les variables du fichier .env
    dotenvy::dotenv().ok();

    // Initialiser les logs
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Lire les arguments et la configuration
    let cli = Cli::parse();

    match cli.cmd {
        Cmd::Run => agent::run(cli.cfg).await,
        Cmd::Status => agent::status(cli.cfg).await,
        Cmd::Jobs => agent::list_jobs(cli.cfg).await,
        Cmd::Artifacts => agent::list_artifacts(cli.cfg).await,
        Cmd::Publish { file, kind } => agent::publish(cli.cfg, file, kind).await,
    }
}
