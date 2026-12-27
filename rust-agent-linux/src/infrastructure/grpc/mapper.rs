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
pub fn to_pb(env: Envelope, info: &MachineInfo) -> pb::AgentMessage {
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
                    memory_total_mb: (gpu.memory_total_bytes / MB) as i64,
                    driver_version: gpu.driver_version,
                    cuda_version: String::new(),
                })
                .collect();

            let running = active_jobs.into_iter().map(running).collect();

            P::Register(pb::Register {
                agent_id,
                name: if info.hostname.is_empty() {
                    "agent".to_string()
                } else {
                    info.hostname
                },
                agent_version: env!("CARGO_PKG_VERSION").to_string(),

                os: if cfg!(windows) {
                    "windows".to_string()
                } else {
                    "linux".to_string()
                },

                cpu_cores: info.cpu_cores as i32,

                ram_total_mb: (info.total_ram_bytes / MB) as i64,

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
            let running = active_jobs.into_iter().map(running).collect();

            P::Heartbeat(pb::Heartbeat {
                gpus: info
                    .gpus
                    .iter()
                    .enumerate()
                    .map(|(i, gpu)| {
                        let used = telemetry.gpu_mem_used.get(i).copied().unwrap_or(0);
                        pb::GpuSample {
                            index: gpu.index as i32,
                            memory_free_mb: (gpu.memory_total_bytes.saturating_sub(used) / MB)
                                as i64,
                            utilization_percent: telemetry.gpu_usage.get(i).copied().unwrap_or(0.0)
                                as i32,
                            temperature_c: telemetry.gpu_temp.get(i).copied().unwrap_or(0),
                        }
                    })
                    .collect(),

                cpu_percent: telemetry.cpu_usage as f64,

                ram_free_mb: (telemetry.ram_available / MB) as i64,

                running,
            })
        }

        // -------------------------------------------------
        // PROGRESS
        // -------------------------------------------------
        AgentMsg::Progress {
            job,
            epoch,
            total_epochs,
            loss,
            percent,
        } => P::Progress(pb::Progress {
            job_id: job.job_id,
            attempt_id: job.attempt_id,
            epoch,
            total_epochs,
            loss,
            percent,
        }),

        // -------------------------------------------------
        // CHECKPOINT SAVED
        // -------------------------------------------------
        AgentMsg::CheckpointSaved {
            job,
            epoch,
            storage_key,
            sha256,
            size_bytes,
        } => P::CheckpointSaved(pb::CheckpointSaved {
            job_id: job.job_id,
            attempt_id: job.attempt_id,
            epoch,
            storage_key,
            sha256,
            size_bytes: size_bytes as i64,
        }),

        // -------------------------------------------------
        // FINISHED
        // -------------------------------------------------
        AgentMsg::Finished {
            job,
            status,
            message,
            accuracy,
            last_checkpoint_epoch,
            log_tail,
        } => {
            let outcome = match status.as_str() {
                "completed" | "succeeded" => pb::Outcome::Succeeded,
                "failed" => pb::Outcome::Failed,
                "stopped" => pb::Outcome::Stopped,
                "fenced" => pb::Outcome::Fenced,
                "interrupted" => pb::Outcome::Interrupted,
                _ => pb::Outcome::Unspecified,
            };

            let error = if outcome == pb::Outcome::Failed {
                message
            } else {
                String::new()
            };

            P::Finished(pb::Finished {
                log_tail: if outcome == pb::Outcome::Failed {
                    log_tail
                } else {
                    String::new()
                },
                job_id: job.job_id,
                attempt_id: job.attempt_id,
                outcome: outcome as i32,
                accuracy,
                error,
                last_checkpoint_epoch,
                // Le serveur n'a pas encore de route de dépôt des résultats.
                result_key: String::new(),
                result_sha256: String::new(),
                result_size_bytes: 0,
            })
        }

        // -------------------------------------------------
        // COMMAND ACK
        // -------------------------------------------------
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

/// Convertit un message Serveur -> Agent.
pub fn from_pb(message: pb::ServerCommand) -> Option<ServerMsg> {
    use pb::server_command::Payload as P;

    let command_id = message.command_id;

    Some(match message.payload? {
        // -------------------------------------------------
        // REGISTERED
        // -------------------------------------------------
        P::Registered(registered) => ServerMsg::Registered {
            heartbeat_interval_ms: i64::from(registered.heartbeat_interval_seconds) * 1000,
            lease_ms: i64::from(registered.lease_ttl_seconds) * 1000,
            storage_url: registered.storage_url,
        },

        // -------------------------------------------------
        // LAUNCH
        // -------------------------------------------------
        P::Launch(launch) => {
            let params = launch.params.unwrap_or_default();

            let gpu_indices = launch
                .gpu_indices
                .into_iter()
                .filter_map(|index| u32::try_from(index).ok())
                .collect();

            let resume = (launch.resume_from_epoch > 0).then(|| Resume {
                epoch: launch.resume_from_epoch,
                key: launch.resume_checkpoint_key,
                sha256: launch.resume_checkpoint_sha256,
            });

            let files = launch
                .files
                .into_iter()
                .filter_map(|file| {
                    let role = match file.kind() {
                        pb::FileKind::Code => FileRole::Code,
                        pb::FileKind::Dataset => FileRole::Dataset,
                        pb::FileKind::Unspecified => return None,
                    };
                    Some(JobFile {
                        key: file.key,
                        sha256: file.sha256,
                        size_bytes: u64::try_from(file.size_bytes).unwrap_or(0),
                        role,
                        name: file.name,
                    })
                })
                .collect();

            ServerMsg::Launch(LaunchJob {
                command_id,
                job_id: launch.job_id,
                attempt_id: launch.attempt_id,
                // Le fencing se fait par attempt_id.
                fencing_token: 0,
                lease_ms: 0,
                job_type: launch.job_type,
                total_epochs: params.epochs,
                learning_rate: params.learning_rate,
                batch_size: params.batch_size,
                entrypoint: launch.entrypoint,
                config_json: launch.config_json,
                files,
                arguments: Vec::new(),
                env: Default::default(),
                gpu_indices,
                resume,
                max_runtime_secs: launch.max_runtime_seconds,
            })
        }

        // -------------------------------------------------
        // STOP
        // -------------------------------------------------
        P::Stop(stop) => {
            let reason = match stop.reason() {
                pb::StopReason::Cancelled => "cancelled",

                pb::StopReason::StaleAttempt => "stale_attempt",

                pb::StopReason::Reassigned => "reassigned",

                pb::StopReason::Unspecified => "unspecified",
            };

            ServerMsg::Stop(StopJob {
                command_id,
                job_id: stop.job_id,
                attempt_id: stop.attempt_id,
                reason: reason.to_string(),
                checkpoint_first: stop.checkpoint_first,
            })
        }

        // Accusé de réception : ce n'est pas un ordre.
        P::Ack(ack) => ServerMsg::Ack(ack.message_id),

        // -------------------------------------------------
        // CHECKPOINT
        // -------------------------------------------------
        P::Checkpoint(checkpoint) => ServerMsg::Checkpoint(TriggerCheckpoint {
            command_id,
            job_id: checkpoint.job_id,
            attempt_id: checkpoint.attempt_id,
        }),
    })
}
