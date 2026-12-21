
use crate::application::ports::ServerPort;
use crate::domain::*;

use anyhow::Result;
use async_trait::async_trait;

use std::time::Duration;

use tokio::sync::mpsc;
use tokio_stream::{
    wrappers::ReceiverStream,
    StreamExt,
};

use tonic::{
    metadata::MetadataValue,
    transport::Endpoint,
    Request,
};

use super::mapper::{from_pb, to_pb};
use super::pb::worker_gateway_client::WorkerGatewayClient;

/// Ouvre la session bidirectionnelle ComputeHive.
/// Register est obligatoirement le premier message.
pub async fn open_session(
    url: &str,
    token: &str,
    register: Envelope,
) -> Result<(
    mpsc::Sender<Envelope>,
    mpsc::Receiver<ServerMsg>,
)> {
    let channel = Endpoint::from_shared(url.to_string())?
        .connect_timeout(Duration::from_secs(10))
        .http2_keep_alive_interval(Duration::from_secs(10))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true)
        .connect()
        .await?;

    let bearer: MetadataValue<_> =
        format!("Bearer {}", token.trim()).parse()?;

    let mut client =
        WorkerGatewayClient::with_interceptor(
            channel,
            move |mut req: Request<()>| {
                req.metadata_mut()
                    .insert("authorization", bearer.clone());
                Ok(req)
            },
        );

    let (tx, rx) = mpsc::channel::<Envelope>(512);

    tx.send(register)
        .await
        .map_err(|_| {
            anyhow::anyhow!("Impossible d'envoyer Register")
        })?;

    let outbound = ReceiverStream::new(rx).map(to_pb);

    let response = client.communicate(outbound).await?;

    let mut inbound = response.into_inner();

    let (server_tx, server_rx) =
        mpsc::channel::<ServerMsg>(256);

    tokio::spawn(async move {
        loop {
            match inbound.message().await {
                Ok(Some(message)) => {
                    if let Some(command) = from_pb(message) {
                        if server_tx.send(command).await.is_err() {
                            break;
                        }
                    }
                }

                Ok(None) => {
                    tracing::warn!("Stream ComputeHive terminé");
                    break;
                }

                Err(error) => {
                    tracing::warn!(
                        "Erreur gRPC ComputeHive: {}",
                        error
                    );
                    break;
                }
            }
        }
    });

    Ok((tx, server_rx))
}

/// Adaptateur du port ServerPort.
pub struct GrpcServer {
    url: String,
    token: String,
}

impl GrpcServer {
    pub fn new(url: String, token: String) -> Self {
        Self { url, token }
    }
}

#[async_trait]
impl ServerPort for GrpcServer {
    async fn connect(
        &self,
        registration: Envelope,
    ) -> Result<(
        mpsc::Sender<Envelope>,
        mpsc::Receiver<ServerMsg>,
    )> {
        open_session(
            &self.url,
            &self.token,
            registration,
        )
            .await
    }
}
