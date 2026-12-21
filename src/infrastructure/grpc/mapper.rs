
use super::pb;
use crate::domain::*;

const MB: u64 = 1024 * 1024;

/// Convertit une référence de job vers le message Protobuf.
fn running(job: JobRef) -> pb::RunningJob {
    pb::RunningJob {
        job_id: job.job_id,
        attempt_id: job.attempt_id,
    }
}

/// Convertit un message Agent -> Serveur.
pub fn to_pb(env: Envelope) -> pb::AgentMessage {
    use pb::agent_message::Payload as P;

    let payload = match env.msg {
        // -------------------------------------------------
        // REGISTER
        // -------------------------------------------------
        AgentMsg::Register {
            agent_id,
            info,
            active_jobs,
            ..
        } => {
            // Calculer avant de consommer le vecteur GPU.
            let has_cuda = !info.gpus.is_empty();

            let gpus = info
                .gpus
                .into_iter()
                .map(|gpu| pb::GpuInfo {
                    index: gpu.index as i32,
                    name: gpu.name,
                    memory_total_mb:
                    (gpu.memory_total_bytes / MB) as i64,
                    driver_version: String::new(),
                    cuda_version: String::new(),
                })
                .collect();

            let running = active_jobs
                .into_iter()
                .map(running)
                .collect();

            P::Register(pb::Register {
                agent_id,
                name: info.hostname,
                agent_version: env!("CARGO_PKG_VERSION").to_string(),

                os: if cfg!(windows) {
                    "windows".to_string()
                } else if cfg!(target_os = "macos") {
                    "macos".to_string()
                } else {
                    "linux".to_string()
                },

                cpu_cores: info.cpu_cores as i32,

                ram_total_mb:
                (info.total_ram_bytes / MB) as i64,

                gpus,

                capabilities: Some(pb::Capabilities {
                    cuda: has_cuda,
                    containers: false,
                }),

                running,
            })
        }

        // -------------------------------------------------
        // HEARTBEAT
        // -------------------------------------------------
        AgentMsg::Heartbeat {
            telemetry,
            active_jobs,
        } => {
            let running = active_jobs
                .into_iter()
                .map(running)
                .collect();

            P::Heartbeat(pb::Heartbeat {
                gpus: Vec::new(),

                cpu_percent: telemetry.cpu_usage as f64,

                ram_free_mb:
                (telemetry.ram_available / MB) as i64,

                running,
            })
        }

        // -------------------------------------------------
        // PROGRESS
        // -------------------------------------------------
        AgentMsg::Progress {
            job,
            epoch,
            loss,
            ..
        } => {
            P::Progress(pb::Progress {
                job_id: job.job_id,
                attempt_id: job.attempt_id,
                epoch,
                total_epochs: 0,
                loss: loss.unwrap_or(0.0),
                percent: 0.0,
            })
        }

        // -------------------------------------------------
        // CHECKPOINT SAVED
        // -------------------------------------------------
        AgentMsg::CheckpointSaved {
            job,
            epoch,
            artifact_id,
            sha256,
            size_bytes,
            ..
        } => {
            P::CheckpointSaved(pb::CheckpointSaved {
                job_id: job.job_id,
                attempt_id: job.attempt_id,
                epoch,
                storage_key: artifact_id,
                sha256,
                size_bytes: size_bytes as i64,
            })
        }

        // -------------------------------------------------
        // FINISHED
        // -------------------------------------------------
        AgentMsg::Finished {
            job,
            status,
            message,
            ..
        } => {
            let outcome = match status.as_str() {
                "completed" | "succeeded" => {
                    pb::Outcome::Succeeded
                }

                "failed" => {
                    pb::Outcome::Failed
                }

                "stopped" => {
                    pb::Outcome::Stopped
                }

                // Fenced et Interrupted ne sont pas
                // des variantes de Outcome dans le protocole.
                "fenced" | "interrupted" => {
                    pb::Outcome::Unspecified
                }

                _ => {
                    pb::Outcome::Unspecified
                }
            };

            let error = if outcome == pb::Outcome::Failed {
                message
            } else {
                String::new()
            };

            P::Finished(pb::Finished {
                job_id: job.job_id,
                attempt_id: job.attempt_id,
                outcome: outcome as i32,
                accuracy: 0.0,
                error,
                last_checkpoint_epoch: 0,
            })
        }

        // -------------------------------------------------
        // COMMAND ACK
        // -------------------------------------------------
        AgentMsg::CommandAck {
            command_id,
            accepted,
            reason,
        } => {
            P::CommandAck(pb::CommandAck {
                command_id,
                accepted,
                reason,
            })
        }
    };

    pb::AgentMessage {
        message_id: env.message_id,
        payload: Some(payload),
    }
}

/// Convertit un message Serveur -> Agent.
pub fn from_pb(
    message: pb::ServerCommand,
) -> Option<ServerMsg> {
    use pb::server_command::Payload as P;

    let command_id = message.command_id;

    Some(match message.payload? {
        // -------------------------------------------------
        // REGISTERED
        // -------------------------------------------------
        P::Registered(registered) => {
            ServerMsg::Registered {
                heartbeat_interval_ms:
                i64::from(
                    registered.heartbeat_interval_seconds
                ) * 1000,

                lease_ms:
                i64::from(
                    registered.lease_ttl_seconds
                ) * 1000,
            }
        }

        // -------------------------------------------------
        // LAUNCH
        // -------------------------------------------------
        P::Launch(launch) => {
            let params = launch.params;

            let total_epochs = params
                .as_ref()
                .map(|p| p.epochs)
                .unwrap_or(0);

            let gpu_indices = launch
                .gpu_indices
                .into_iter()
                .filter_map(|index| {
                    u32::try_from(index).ok()
                })
                .collect();

            ServerMsg::Launch(LaunchJob {
                command_id,

                job_id: launch.job_id,
                attempt_id: launch.attempt_id,

                // Champs absents du contrat v1.
                fencing_token: 0,
                lease_ms: 0,
                entrypoint: String::new(),
                arguments: Vec::new(),
                env: Default::default(),

                gpu_indices,
                total_epochs,

                // Informations non transmises par LaunchJob v1.
                sources: Vec::new(),
                resume: None,
                sink: None,
                max_runtime_secs: 0,
            })
        }

        // -------------------------------------------------
        // STOP
        // -------------------------------------------------
        P::Stop(stop) => {
            let reason = match stop.reason() {
                pb::StopReason::Cancelled => {
                    "cancelled"
                }

                pb::StopReason::StaleAttempt => {
                    "stale_attempt"
                }

                pb::StopReason::Reassigned => {
                    "reassigned"
                }

                pb::StopReason::Unspecified => {
                    "unspecified"
                }
            };

            ServerMsg::Stop(StopJob {
                command_id,
                job_id: stop.job_id,
                attempt_id: stop.attempt_id,
                reason: reason.to_string(),
                checkpoint_first: stop.checkpoint_first,
            })
        }

        // -------------------------------------------------
        // CHECKPOINT
        // -------------------------------------------------
        P::Checkpoint(checkpoint) => {
            ServerMsg::Checkpoint(TriggerCheckpoint {
                command_id,
                job_id: checkpoint.job_id,
                attempt_id: checkpoint.attempt_id,
            })
        }
    })
}
