//! État partagé de l'application.
//! Ne dépend que des ports (jamais d'un adaptateur concret).

use crate::application::ports::*;
use crate::config::Config;
use crate::domain::*;

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

use tokio::sync::mpsc;
use tracing::{error, warn};

/// Messages de contrôle envoyés au superviseur d'un job.
pub enum JobCtl {
    Stop {
        reason: String,
        checkpoint_first: bool,
    },
    Checkpoint,
    Fence,
}

pub struct JobHandle {
    pub attempt_id: i64,
    pub fencing_token: i64,
    pub lease_ms: i64,
    pub gpus: Vec<u32>,
    pub ctl: mpsc::Sender<JobCtl>,
}

/// Les adaptateurs injectés par la racine de composition.
pub struct Ports {
    pub store: Arc<dyn PersistencePort>,
    pub monitor: Arc<dyn MonitorPort>,
    pub storage: Arc<dyn StoragePort>,
    pub runner: Arc<dyn ProcessRunnerPort>,
    pub workspace: Arc<dyn WorkspacePort>,
    pub checkpoints: Arc<dyn CheckpointPort>,
    pub artifacts: Arc<dyn ArtifactPort>,
    pub server: Arc<dyn ServerPort>,
}

pub struct AppContext {
    pub cfg: Config,
    pub agent_id: String,
    pub info: MachineInfo,

    pub store: Arc<dyn PersistencePort>,
    pub monitor: Arc<dyn MonitorPort>,
    pub storage: Arc<dyn StoragePort>,
    pub runner: Arc<dyn ProcessRunnerPort>,
    pub workspace: Arc<dyn WorkspacePort>,
    pub checkpoints: Arc<dyn CheckpointPort>,
    pub artifacts: Arc<dyn ArtifactPort>,
    pub server: Arc<dyn ServerPort>,

    pub tx: Mutex<Option<mpsc::Sender<Envelope>>>,

    /// Vrai uniquement après réception du message Registered.
    pub registered: AtomicBool,

    pub jobs: Mutex<HashMap<String, JobHandle>>,
    pub last_ack: Mutex<Instant>,

    pub hb_ms: AtomicI64,
    pub lease_ms: AtomicI64,
}

impl AppContext {
    pub fn new(cfg: Config, agent_id: String, info: MachineInfo, p: Ports) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            agent_id,
            info,

            store: p.store,
            monitor: p.monitor,
            storage: p.storage,
            runner: p.runner,
            workspace: p.workspace,
            checkpoints: p.checkpoints,
            artifacts: p.artifacts,
            server: p.server,

            tx: Mutex::new(None),

            registered: AtomicBool::new(false),

            jobs: Mutex::new(HashMap::new()),
            last_ack: Mutex::new(Instant::now()),

            hb_ms: AtomicI64::new(5000),
            lease_ms: AtomicI64::new(30_000),
        })
    }

    /// Vérifie si le canal gRPC est ouvert.
    pub fn is_connected(&self) -> bool {
        self.tx.lock().unwrap().is_some()
    }

    /// Vérifie si le serveur a enregistré l'agent.
    pub fn is_registered(&self) -> bool {
        self.registered.load(Ordering::Relaxed)
    }

    fn try_send(&self, env: Envelope) {
        let tx = self.tx.lock().unwrap().clone();

        if let Some(tx) = tx {
            let _ = tx.try_send(env);
        }
    }

    /// Message persisté en outbox jusqu'à l'ACK serveur.
    pub fn durable(&self, msg: AgentMsg) -> bool {
        let env = Envelope::new(msg);

        if let Err(e) = self.store.outbox_push(&env) {
            // Ne jamais envoyer un message durable qui n'est pas persisté :
            // il serait perdu si le stream gRPC se coupait avant son ACK.
            error!("outbox: impossible de persister le message durable : {e:#}");
            return false;
        }

        self.try_send(env);
        true
    }

    /// Message éphémère.
    pub fn volatile(&self, msg: AgentMsg) {
        self.try_send(Envelope::new(msg));
    }

    pub fn flush_outbox(&self) {
        match self.store.outbox_pending() {
            Ok(v) => v.into_iter().for_each(|e| self.try_send(e)),
            Err(e) => warn!("outbox: {e:#}"),
        }
    }

    pub fn active_refs(&self) -> Vec<JobRef> {
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .map(|(id, h)| JobRef {
                job_id: id.clone(),
                attempt_id: h.attempt_id,
                fencing_token: h.fencing_token,
            })
            .collect()
    }

    /// Enregistre le résultat puis envoie l'ACK durable.
    pub fn ack(&self, id: &str, ctype: &str, ok: bool, reason: &str) {
        if let Err(e) = self
            .store
            .command_record(id, ctype, &format!("{ok}:{reason}"))
        {
            error!("command_record: {e:#}");
        }

        self.durable(AgentMsg::CommandAck {
            command_id: id.to_string(),
            accepted: ok,
            reason: reason.to_string(),
        });
    }

    /// Libère l'emplacement si c'est la bonne tentative.
    pub fn release_job(&self, job_id: &str, attempt_id: i64) {
        let mut jobs = self.jobs.lock().unwrap();

        if jobs
            .get(job_id)
            .map(|h| h.attempt_id == attempt_id)
            .unwrap_or(false)
        {
            jobs.remove(job_id);
        }
    }

    pub fn lease_default_ms(&self) -> i64 {
        self.lease_ms.load(Ordering::Relaxed)
    }
}
