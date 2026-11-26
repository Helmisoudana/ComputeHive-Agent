//! Conversions Protobuf <-> domaine.
use super::pb;
use crate::domain::*;

fn jr_pb(j: JobRef) -> pb::JobRef {
    pb::JobRef {
        job_id: j.job_id,
        attempt_id: j.attempt_id,
        fencing_token: j.fencing_token,
    }
}

fn src_from(s: pb::ArtifactSource) -> ArtifactSource {
    ArtifactSource {
        artifact_id: s.artifact_id,
        agent_addr: s.agent_addr,
        sha256: s.sha256,
        size_bytes: s.size_bytes,
        ticket: s.ticket,
        kind: s.kind,
        file_name: s.file_name,
    }
}

pub fn to_pb(env: Envelope) -> pb::AgentMessage {
    use pb::agent_message::Payload as P;
    let payload = match env.msg {
        AgentMsg::Register {
            agent_id,
            info,
            p2p_host,
            p2p_port,
            active_jobs,
        } => P::Register(pb::Register {
            agent_id,
            hostname: info.hostname,
            os: info.os,
            cpu_model: info.cpu_model,
            cpu_cores: info.cpu_cores,
            total_ram_bytes: info.total_ram_bytes,
            gpus: info
                .gpus
                .into_iter()
                .map(|g| pb::GpuInfo {
                    index: g.index,
                    name: g.name,
                    memory_total_bytes: g.memory_total_bytes,
                })
                .collect(),
            p2p_host,
            p2p_port,
            active_jobs: active_jobs.into_iter().map(jr_pb).collect(),
        }),
        AgentMsg::Heartbeat {
            telemetry,
            active_jobs,
        } => P::Heartbeat(pb::Heartbeat {
            cpu_usage: telemetry.cpu_usage,
            ram_used: telemetry.ram_used,
            ram_available: telemetry.ram_available,
            gpu_usage: telemetry.gpu_usage,
            gpu_mem_used: telemetry.gpu_mem_used,
            active_jobs: active_jobs.into_iter().map(jr_pb).collect(),
        }),
        AgentMsg::Progress {
            job,
            epoch,
            step,
            loss,
        } => P::Progress(pb::Progress {
            job: Some(jr_pb(job)),
            epoch,
            step,
            loss: loss.unwrap_or(0.0),
            has_loss: loss.is_some(),
        }),
        AgentMsg::CheckpointSaved {
            job,
            epoch,
            step,
            artifact_id,
            sha256,
            size_bytes,
            holder_agent_id,
        } => P::CheckpointSaved(pb::CheckpointSaved {
            job: Some(jr_pb(job)),
            epoch,
            step,
            artifact_id,
            sha256,
            size_bytes,
            holder_agent_id,
        }),
        AgentMsg::Finished {
            job,
            status,
            message,
            result,
        } => P::Finished(pb::Finished {
            job: Some(jr_pb(job)),
            status,
            message,
            result: result.map(|r| pb::ResultArtifact {
                artifact_id: r.artifact_id,
                sha256: r.sha256,
                size_bytes: r.size_bytes,
                holder_agent_id: r.holder_agent_id,
            }),
        }),
        AgentMsg::CommandAck {
            command_id,
            accepted,
            reason,
        } => P::CommandAck(pb::CommandAck {
            command_id,
            accepted,
            reason,
        }),
    };
    pb::AgentMessage {
        message_id: env.message_id,
        payload: Some(payload),
    }
}

pub fn from_pb(m: pb::ServerMessage) -> Option<ServerMsg> {
    use pb::server_message::Payload as P;
    Some(match m.payload? {
        P::Registered(r) => ServerMsg::Registered {
            heartbeat_interval_ms: r.heartbeat_interval_ms,
            lease_ms: r.lease_ms,
        },
        P::LaunchJob(l) => ServerMsg::Launch(LaunchJob {
            command_id: l.command_id,
            job_id: l.job_id,
            attempt_id: l.attempt_id,
            fencing_token: l.fencing_token,
            lease_ms: l.lease_ms,
            entrypoint: l.entrypoint,
            arguments: l.arguments,
            env: l.environment,
            gpu_indices: l.gpu_indices,
            total_epochs: l.total_epochs,
            sources: l.sources.into_iter().map(src_from).collect(),
            resume: l.resume.map(src_from),
            sink: l.sink.map(|s| Sink {
                agent_id: s.agent_id,
                addr: s.addr,
                ticket: s.ticket,
            }),
            max_runtime_secs: l.max_runtime_secs,
        }),
        P::StopJob(s) => ServerMsg::Stop(StopJob {
            command_id: s.command_id,
            job_id: s.job_id,
            attempt_id: s.attempt_id,
            reason: s.reason,
            checkpoint_first: s.checkpoint_first,
        }),
        P::TriggerCheckpoint(t) => ServerMsg::Checkpoint(TriggerCheckpoint {
            command_id: t.command_id,
            job_id: t.job_id,
            attempt_id: t.attempt_id,
        }),
        P::Ack(a) => ServerMsg::Ack(a.message_id),
    })
}
