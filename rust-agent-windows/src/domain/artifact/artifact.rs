use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultArtifact {
    pub artifact_id: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub holder_agent_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactSource {
    pub artifact_id: String,
    pub agent_addr: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub ticket: String,
    pub kind: String,
    pub file_name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sink {
    pub agent_id: String,
    pub addr: String,
    pub ticket: String,
}
