pub mod grpc_client;
pub mod grpc_server;
pub mod mapper;

/// Code généré par tonic/prost depuis proto/worker.proto (client ET serveur).
pub mod pb {
    tonic::include_proto!("worker");
}
