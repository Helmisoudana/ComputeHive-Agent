use crate::domain::artifact::{ArtifactSource, Sink};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobRef {
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
}
#[derive(Debug, Clone)]
pub struct LaunchJob {
    pub command_id: String,
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
    pub lease_ms: i64,
    pub entrypoint: String,
    pub arguments: Vec<String>,
    pub env: HashMap<String, String>,
    pub gpu_indices: Vec<u32>,
    pub total_epochs: i32,
    pub sources: Vec<ArtifactSource>,
    pub resume: Option<ArtifactSource>,
    pub sink: Option<Sink>,
    pub max_runtime_secs: i64,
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
    pub result: Option<crate::domain::artifact::ResultArtifact>,
}

impl JobOutcome {
    pub fn new(status: &str, message: impl Into<String>) -> Self {
        Self {
            status: status.to_string(),
            message: message.into(),
            result: None,
        }
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new("failed", message)
    }
    pub fn completed(result: Option<crate::domain::artifact::ResultArtifact>) -> Self {
        Self {
            status: "completed".into(),
            message: String::new(),
            result,
        }
    }
}
