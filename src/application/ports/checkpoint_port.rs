use anyhow::Result;
use async_trait::async_trait;
use std::path::Path;
#[async_trait]
pub trait CheckpointPort: Send + Sync {
    async fn verify(&self, path: &Path, expected_sha256: &str) -> Result<bool>;
    async fn retain_latest(&self, job_id: &str, keep: usize) -> Result<()>;
}
