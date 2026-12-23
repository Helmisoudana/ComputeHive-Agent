use crate::application::ports::{CheckpointPort, StorePort};
use crate::infrastructure::storage::artifact_cache::sha256_file;
use anyhow::Result;
use async_trait::async_trait;
use std::{path::Path, sync::Arc};

pub async fn verify_checkpoint(path: &Path, expected: &str) -> Result<bool> {
    Ok(sha256_file(path).await?.eq_ignore_ascii_case(expected))
}

/// Adaptateur CheckpointPort.
pub struct FsCheckpoints {
    store: Arc<dyn StorePort>,
}

impl FsCheckpoints {
    pub fn new(store: Arc<dyn StorePort>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl CheckpointPort for FsCheckpoints {
    async fn verify(&self, path: &Path, expected_sha256: &str) -> Result<bool> {
        verify_checkpoint(path, expected_sha256).await
    }

    async fn retain_latest(&self, job_id: &str, keep: usize) -> Result<()> {
        self.store.prune_checkpoints(job_id, keep)
    }
}
