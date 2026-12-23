use crate::domain::Envelope;
use anyhow::Result;
use serde::Serialize;
use std::path::PathBuf;
#[derive(Debug, Clone)]
pub struct JobRecord {
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
    pub pid: Option<u32>,
    pub status: String,
    pub epoch: i32,
    pub step: i64,
    pub checkpoint_sha: Option<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ArtifactRow {
    pub sha256: String,
    pub kind: String,
    pub job_id: String,
    pub size: u64,
    pub origin: String,
    pub pinned: bool,
}
#[derive(Debug, Clone)]
pub struct PushMeta {
    pub artifact_id: String,
    pub sha256: String,
    pub size: u64,
    pub kind: String,
    pub job_id: String,
    pub attempt_id: i64,
    pub file_name: String,
}
pub trait PersistencePort: Send + Sync {
    fn outbox_push(&self, env: &Envelope) -> Result<()>;
    fn outbox_pending(&self) -> Result<Vec<Envelope>>;
    fn outbox_ack(&self, message_id: &str) -> Result<()>;
    fn outbox_purge(&self, older_than_secs: i64) -> Result<()>;
    fn command_result(&self, command_id: &str) -> Result<Option<String>>;
    fn command_record(&self, command_id: &str, ctype: &str, result: &str) -> Result<()>;
    fn commands_purge(&self, older_than_secs: i64) -> Result<()>;
    fn job_save(&self, r: &JobRecord) -> Result<()>;
    fn job_remove(&self, job_id: &str) -> Result<()>;
    fn jobs_all(&self) -> Result<Vec<JobRecord>>;
    fn artifact_path(&self, sha: &str) -> Result<Option<PathBuf>>;
    fn artifact_register(&self, a: &ArtifactRow) -> Result<()>;
    fn artifact_touch(&self, sha: &str) -> Result<()>;
    fn artifact_pin(&self, sha: &str, pinned: bool) -> Result<()>;
    fn artifacts_list(&self) -> Result<Vec<ArtifactRow>>;
    fn artifacts_total_size(&self) -> Result<u64>;
    fn evict(&self, need_bytes: u64, max_bytes: u64) -> Result<()>;
    fn prune_checkpoints(&self, job_id: &str, keep: usize) -> Result<()>;
}
// Backward-compatible trait name for existing adapters.
pub use PersistencePort as StorePort;
