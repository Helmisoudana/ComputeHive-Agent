use crate::domain::{Envelope, ServerMsg};
use anyhow::Result;
use async_trait::async_trait;
#[async_trait]
pub trait ServerPort: Send + Sync {
    async fn connect(
        &self,
        registration: Envelope,
    ) -> Result<(
        tokio::sync::mpsc::Sender<Envelope>,
        tokio::sync::mpsc::Receiver<ServerMsg>,
    )>;
}
