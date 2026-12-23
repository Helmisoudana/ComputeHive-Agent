pub mod grpc_client;
pub mod grpc_server;
pub mod mapper;

/// Protobuf ComputeHive Worker v1.
pub mod pb {
    tonic::include_proto!("computehive.worker.v1");
}
