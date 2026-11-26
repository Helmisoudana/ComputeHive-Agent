use crate::domain::artifact::ResultArtifact;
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
        step: i64,
        loss: Option<f64>,
    },
    CheckpointSaved {
        job: JobRef,
        epoch: i32,
        step: i64,
        artifact_id: String,
        sha256: String,
        size_bytes: u64,
        holder_agent_id: String,
    },
    Finished {
        job: JobRef,
        status: String,
        message: String,
        result: Option<ResultArtifact>,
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
    },
    Launch(LaunchJob),
    Stop(StopJob),
    Checkpoint(TriggerCheckpoint),
    Ack(String),
}
