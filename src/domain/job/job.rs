use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::domain::artifact::{ArtifactSource, Sink};
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobRef { pub job_id: String, pub attempt_id: i64, pub fencing_token: i64 }
#[derive(Debug, Clone)]
pub struct LaunchJob { pub command_id: String, pub job_id: String, pub attempt_id: i64, pub fencing_token: i64, pub lease_ms: i64, pub entrypoint: String, pub arguments: Vec<String>, pub env: HashMap<String,String>, pub gpu_indices: Vec<u32>, pub total_epochs: i32, pub sources: Vec<ArtifactSource>, pub resume: Option<ArtifactSource>, pub sink: Option<Sink>, pub max_runtime_secs: i64 }
#[derive(Debug, Clone)]
pub struct StopJob { pub command_id: String, pub job_id: String, pub attempt_id: i64, pub reason: String, pub checkpoint_first: bool }
#[derive(Debug, Clone)]
pub struct TriggerCheckpoint { pub command_id: String, pub job_id: String, pub attempt_id: i64 }
