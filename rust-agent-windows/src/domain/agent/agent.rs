use crate::domain::job::{JobRef, LaunchJob, StopJob, TriggerCheckpoint};
use crate::domain::machine::{MachineInfo, Telemetry};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AgentMsg {
    Register {
        agent_id: String,
        info: MachineInfo,
        p2p_host: String,
        p2p_port: u32,
        active_jobs: Vec<JobRef>,
    },
    Heartbeat {
        telemetry: Telemetry,
        active_jobs: Vec<JobRef>,
    },
    Progress {
        job: JobRef,
        epoch: i32,
        total_epochs: i32,
        loss: f64,
        percent: f64,
    },
    CheckpointSaved {
        job: JobRef,
        epoch: i32,
        storage_key: String,
        sha256: String,
        size_bytes: u64,
    },
    Finished {
        job: JobRef,
        status: String,
        message: String,
        accuracy: f64,
        last_checkpoint_epoch: i32,
        #[serde(default)]
        log_tail: String,
        #[serde(default)]
        result_key: String,
        #[serde(default)]
        result_sha256: String,
        #[serde(default)]
        result_size_bytes: u64,
    },
    CommandAck {
        command_id: String,
        accepted: bool,
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub message_id: String,
    pub msg: AgentMsg,
}
impl Envelope {
    pub fn new(msg: AgentMsg) -> Self {
        Self {
            message_id: uuid::Uuid::new_v4().to_string(),
            msg,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ServerMsg {
    Registered {
        heartbeat_interval_ms: i64,
        lease_ms: i64,
        storage_url: String,
    },
    Launch(LaunchJob),
    Stop(StopJob),
    Checkpoint(TriggerCheckpoint),
    Ack(String),
}
