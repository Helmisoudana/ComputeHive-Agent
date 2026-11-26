//! Faux serveur WorkerService : répond Ack à tout et joue un scénario.
use rust_agent::infrastructure::grpc::pb::{
    self,
    worker_service_server::{WorkerService, WorkerServiceServer},
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::{transport::Server, Request, Response, Status, Streaming};

pub type Scenario = Box<dyn FnMut(&pb::AgentMessage) -> Vec<pb::ServerMessage> + Send>;
pub type Received = Arc<Mutex<Vec<pb::AgentMessage>>>;

struct Mock {
    received: Received,
    scenario: Arc<Mutex<Scenario>>,
}

#[tonic::async_trait]
impl WorkerService for Mock {
    type SessionStream = ReceiverStream<Result<pb::ServerMessage, Status>>;

    async fn session(
        &self,
        req: Request<Streaming<pb::AgentMessage>>,
    ) -> Result<Response<Self::SessionStream>, Status> {
        let mut inbound = req.into_inner();
        let (tx, rx) = mpsc::channel(64);
        let received = self.received.clone();
        let scenario = self.scenario.clone();
        tokio::spawn(async move {
            while let Ok(Some(m)) = inbound.message().await {
                use pb::server_message::Payload as SP;
                let ack = pb::ServerMessage {
                    payload: Some(SP::Ack(pb::Ack {
                        message_id: m.message_id.clone(),
                    })),
                };
                let _ = tx.send(Ok(ack)).await;
                let outs = (scenario.lock().unwrap())(&m);
                received.lock().unwrap().push(m);
                for o in outs {
                    if tx.send(Ok(o)).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Response::new(ReceiverStream::new(rx)))
    }
}

pub fn registered(heartbeat_ms: i64, lease_ms: i64) -> pb::ServerMessage {
    pb::ServerMessage {
        payload: Some(pb::server_message::Payload::Registered(pb::Registered {
            heartbeat_interval_ms: heartbeat_ms,
            lease_ms,
        })),
    }
}

pub async fn start(scenario: Scenario) -> (SocketAddr, Received) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let received: Received = Arc::new(Mutex::new(Vec::new()));
    let mock = Mock {
        received: received.clone(),
        scenario: Arc::new(Mutex::new(scenario)),
    };
    tokio::spawn(async move {
        let _ = Server::builder()
            .add_service(WorkerServiceServer::new(mock))
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await;
    });
    (addr, received)
}
