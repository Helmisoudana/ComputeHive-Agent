//! Tests d'intégration face à un faux serveur gRPC.
#[path = "../fakes/mod.rs"]
mod fakes;

use fakes::mock_server::{self};
use rust_agent::infrastructure::agent_runtime;
use rust_agent::infrastructure::grpc::pb::{self, agent_message::Payload as AP};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_registers_first_and_sends_heartbeats() {
    let tmp = tempfile::tempdir().unwrap();
    let (addr, received) = mock_server::start(Box::new(|message| match &message.payload {
        Some(AP::Register(_)) => vec![mock_server::registered(1, 30)],
        _ => vec![],
    }))
    .await;

    let cfg = fakes::test_config(tmp.path(), &format!("http://127.0.0.1:{}", addr.port()));
    let agent = tokio::spawn(agent_runtime::run(cfg));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);

    loop {
        let (registered, heartbeats) = {
            let messages = received.lock().unwrap();
            let registered = matches!(
                messages.first().and_then(|m| m.payload.as_ref()),
                Some(AP::Register(_))
            );
            let heartbeats = messages
                .iter()
                .filter(|m| matches!(m.payload, Some(AP::Heartbeat(_))))
                .count();
            (registered, heartbeats)
        };
        if registered && heartbeats >= 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "Register/Heartbeat non reçu"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    agent.abort();
    let messages = received.lock().unwrap();
    let register = match &messages[0].payload {
        Some(AP::Register(register)) => register,
        other => panic!("Register attendu en premier, reçu {other:?}"),
    };
    assert!(!register.agent_id.is_empty());
    assert!(register.capabilities.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_job_type_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let (addr, received) = mock_server::start(Box::new(|message| match &message.payload {
        Some(AP::Register(_)) => vec![
            mock_server::registered(1, 30),
            pb::ServerCommand {
                command_id: "launch-unknown".into(),
                payload: Some(pb::server_command::Payload::Launch(pb::LaunchJob {
                    job_id: "job-1".into(),
                    attempt_id: 1,
                    job_type: "UNKNOWN".into(),
                    ..Default::default()
                })),
            },
        ],
        _ => vec![],
    }))
    .await;

    let cfg = fakes::test_config(tmp.path(), &format!("http://127.0.0.1:{}", addr.port()));
    let agent = tokio::spawn(agent_runtime::run(cfg));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);

    let ack = loop {
        let found = received
            .lock()
            .unwrap()
            .iter()
            .find_map(|message| match &message.payload {
                Some(AP::CommandAck(ack)) if ack.command_id == "launch-unknown" => {
                    Some(ack.clone())
                }
                _ => None,
            });
        if let Some(ack) = found {
            break ack;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "ACK du Launch non reçu"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };

    agent.abort();
    assert!(!ack.accepted);
    assert_eq!(ack.reason, "unknown_job_type");
}
