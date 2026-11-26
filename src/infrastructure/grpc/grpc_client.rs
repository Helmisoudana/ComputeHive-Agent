use crate::domain::*;
use anyhow::Result;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_stream::{wrappers::ReceiverStream, StreamExt};
use tonic::transport::Endpoint;

use super::mapper::{from_pb, to_pb};
use super::pb::worker_service_client::WorkerServiceClient;
use crate::application::ports::ServerPort;
use async_trait::async_trait;

/// Ouvre la session bidirectionnelle. Le Register est le premier message envoyé.
pub async fn connect(
    url: &str,
    register: Envelope,
) -> Result<(mpsc::Sender<Envelope>, mpsc::Receiver<ServerMsg>)> {
    let channel = Endpoint::from_shared(url.to_string())?
        .connect_timeout(Duration::from_secs(10))
        .http2_keep_alive_interval(Duration::from_secs(10))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true)
        .connect()
        .await?;
    let mut client = WorkerServiceClient::new(channel);

    let (tx, rx) = mpsc::channel::<Envelope>(512);
    tx.send(register)
        .await
        .map_err(|_| anyhow::anyhow!("canal sortant fermé"))?;
    let outbound = ReceiverStream::new(rx).map(to_pb);
    let mut inbound = client.session(outbound).await?.into_inner();

    let (stx, srx) = mpsc::channel::<ServerMsg>(256);
    tokio::spawn(async move {
        loop {
            match inbound.message().await {
                Ok(Some(m)) => {
                    if let Some(sm) = from_pb(m) {
                        if stx.send(sm).await.is_err() {
                            break;
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("erreur stream gRPC: {e}");
                    break;
                }
            }
        }
    });
    Ok((tx, srx))
}

/// Adaptateur ServerPort (gRPC, flux bidirectionnel initié par l'agent).
pub struct GrpcServer {
    url: String,
}

impl GrpcServer {
    pub fn new(url: String) -> Self {
        Self { url }
    }
}

#[async_trait]
impl ServerPort for GrpcServer {
    async fn connect(
        &self,
        registration: Envelope,
    ) -> Result<(mpsc::Sender<Envelope>, mpsc::Receiver<ServerMsg>)> {
        connect(&self.url, registration).await
    }
}
