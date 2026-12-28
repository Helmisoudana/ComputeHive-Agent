use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobRef {
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
}
/// Point de reprise annoncé par le serveur (`resume_*` de `LaunchJob`).
#[derive(Debug, Clone, PartialEq)]
pub struct Resume {
    pub epoch: i32,
    pub key: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FileRole {
    Code,
    Dataset,
}

/// Fichier à télécharger avant le lancement (`JobFile` du proto).
#[derive(Debug, Clone)]
pub struct JobFile {
    pub key: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub role: FileRole,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct LaunchJob {
    pub command_id: String,
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
    pub lease_ms: i64,
    /// Type prédéfini (ex. `MNIST_TRAIN`), ignoré si `entrypoint` est rempli.
    pub job_type: String,
    pub total_epochs: i32,
    pub learning_rate: f64,
    pub batch_size: i32,
    /// Script de l'utilisateur, relatif au zip CODE.
    pub entrypoint: String,
    pub config_json: String,
    pub files: Vec<JobFile>,
    pub arguments: Vec<String>,
    pub env: HashMap<String, String>,
    pub gpu_indices: Vec<u32>,
    pub resume: Option<Resume>,
    pub max_runtime_secs: i64,
}

impl LaunchJob {
    pub fn is_user_job(&self) -> bool {
        !self.entrypoint.is_empty()
    }
}
#[derive(Debug, Clone)]
pub struct StopJob {
    pub command_id: String,
    pub job_id: String,
    pub attempt_id: i64,
    pub reason: String,
    pub checkpoint_first: bool,
}
#[derive(Debug, Clone)]
pub struct TriggerCheckpoint {
    pub command_id: String,
    pub job_id: String,
    pub attempt_id: i64,
}

/// Issue finale d'une tentative (envoyée au serveur dans `Finished`).
/// `status` ∈ completed | failed | stopped | fenced | interrupted.
#[derive(Debug, Clone)]
pub struct JobOutcome {
    pub status: String,
    pub message: String,
    pub accuracy: f64,
    pub last_checkpoint_epoch: i32,
    pub log_tail: String,
    pub result_key: Option<String>,
    pub result_sha256: Option<String>,
    pub result_size_bytes: u64,
}

impl JobOutcome {
    pub fn new(status: &str, message: impl Into<String>) -> Self {
        Self {
            status: status.to_string(),
            message: message.into(),
            accuracy: 0.0,
            last_checkpoint_epoch: 0,
            log_tail: String::new(),
            result_key: None,
            result_sha256: None,
            result_size_bytes: 0,
        }
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new("failed", message)
    }
    pub fn completed(accuracy: f64) -> Self {
        Self {
            accuracy,
            ..Self::new("completed", "")
        }
    }
}
