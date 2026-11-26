use crate::domain::ArtifactSource;
use anyhow::Result;
use async_trait::async_trait;
use std::path::{Path, PathBuf};
#[async_trait]
pub trait ArtifactPort: Send + Sync {
    async fn hash_file(&self, path: &Path) -> Result<String>;
    async fn publish(&self, path: &Path, kind: &str) -> Result<ArtifactSource>;
    fn resolve(&self, sha256: &str) -> Result<Option<PathBuf>>;
}
