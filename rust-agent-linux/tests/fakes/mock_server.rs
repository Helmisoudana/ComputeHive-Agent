use rust_agent::infrastructure::grpc::pb::{
    self,
    worker_gateway_server::{WorkerGateway, WorkerGatewayServer},
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::{transport::Server, Request, Response, Status, Streaming};

pub type Scenario = Box<dyn FnMut(&pb::AgentMessage) -> Vec<pb::ServerCommand> + Send>;
pub type Received = Arc<Mutex<Vec<pb::AgentMessage>>>;

struct Mock {
    received: Received,
    scenario: Arc<Mutex<Scenario>>,
}

#[tonic::async_trait]
impl WorkerGateway for Mock {
    type CommunicateStream = ReceiverStream<Result<pb::ServerCommand, Status>>;

    async fn communicate(
        &self,
        request: Request<Streaming<pb::AgentMessage>>,
    ) -> Result<Response<Self::CommunicateStream>, Status> {
        let mut inbound = request.into_inner();
        let (tx, rx) = mpsc::channel(64);
        let received = self.received.clone();
        let scenario = self.scenario.clone();

        tokio::spawn(async move {
            while let Ok(Some(message)) = inbound.message().await {
                received.lock().unwrap().push(message.clone());
                let outputs = {
                    let mut callback = scenario.lock().unwrap();
                    callback(&message)
                };
                for output in outputs {
                    if tx.send(Ok(output)).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Response::new(ReceiverStream::new(rx)))
    }
}

pub fn registered(heartbeat_seconds: i32, lease_seconds: i32) -> pb::ServerCommand {
    pb::ServerCommand {
        command_id: "registered-1".into(),
        payload: Some(pb::server_command::Payload::Registered(pb::Registered {
            machine_id: "test-machine".into(),
            heartbeat_interval_seconds: heartbeat_seconds,
            lease_ttl_seconds: lease_seconds,
            storage_url: String::new(),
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
            .add_service(WorkerGatewayServer::new(mock))
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await;
    });
    (addr, received)
}
