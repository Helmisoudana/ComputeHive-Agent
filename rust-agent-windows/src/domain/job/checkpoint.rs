#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub artifact_id: String,
    pub sha256: String,
    pub epoch: i32,
    pub step: i64,
    pub size_bytes: u64,
    pub holder_agent_id: String,
}
