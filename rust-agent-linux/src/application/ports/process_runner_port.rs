use anyhow::Result;
use async_trait::async_trait;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use tokio::sync::mpsc;

/// Ce qu'il faut pour lancer l'entraînement (contrat Python <-> agent).
#[derive(Debug, Clone)]
pub struct ProcessSpec {
    /// Interpréteur sélectionné pour ce job (venv si requirements.txt existe).
    pub python: PathBuf,
    pub work_dir: PathBuf,
    pub entrypoint: PathBuf,
    pub arguments: Vec<String>,
    pub env: HashMap<String, String>,
    pub gpu_indices: Vec<u32>,
    pub resume: bool,
}

/// Événements émis par le processus. `Exited` est toujours le dernier, après tous les autres.
#[derive(Debug, Clone, PartialEq)]
pub enum ProcessEvent {
    Progress {
        epoch: i32,
        total: Option<i32>,
        loss: Option<f64>,
    },
    Checkpoint {
        epoch: i32,
        path: String,
    },
    Done {
        accuracy: Option<f64>,
        result: Option<String>,
    },
    Exited {
        success: bool,
        code: Option<i32>,
        stderr_tail: String,
        log_tail: String,
    },
}

pub struct RunningProcess {
    pub pid: Option<u32>,
    pub events: mpsc::Receiver<ProcessEvent>,
}

#[async_trait]
pub trait ProcessRunnerPort: Send + Sync {
    async fn spawn(&self, spec: &ProcessSpec) -> Result<RunningProcess>;
    /// Tue tout l'arbre de processus.
    fn kill_tree(&self, pid: u32);
    /// Demande un checkpoint à la volée (fichier TRIGGER_CHECKPOINT).
    async fn request_checkpoint(&self, work_dir: &Path) -> Result<()>;
    async fn clear_checkpoint_request(&self, work_dir: &Path);
}
