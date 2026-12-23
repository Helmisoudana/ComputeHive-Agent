use super::persistence_port::PushMeta;
use crate::domain::ArtifactSource;
use crate::domain::Sink;
use anyhow::Result;
use async_trait::async_trait;
use std::path::{Path, PathBuf};
#[async_trait]
pub trait TransferPort: Send + Sync {
    async fn fetch(&self, src: &ArtifactSource, job_id: &str, attempt_id: i64) -> Result<PathBuf>;
    async fn push(&self, sink: &Sink, path: &Path, meta: &PushMeta) -> Result<()>;
}
