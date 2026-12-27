//! Cycle complet : faux serveur gRPC (avec Ack) + fausse API HTTP + vrai python3.
#[path = "../fakes/mod.rs"]
mod fakes;

use fakes::mock_server;
use rust_agent::infrastructure::agent_runtime;
use rust_agent::infrastructure::grpc::pb::{
    self, agent_message::Payload as AP, server_command::Payload as SP,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Write,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Blobs = Arc<Mutex<HashMap<String, Vec<u8>>>>;

fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// HTTP minimal : PUT/GET avec jeton Bearer obligatoire.
async fn http(blobs: Blobs) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let blobs = blobs.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                // Parse les en-têtes sans supposer un espace précis après `:`.
                // Le mock doit accepter les variantes de formatage HTTP valides.
                let head_raw = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                let head = head_raw.to_ascii_lowercase();
                let mut words = head_raw.split_whitespace();
                let method = words.next().unwrap_or_default().to_ascii_lowercase();
                let path = words.next().unwrap_or_default().to_string();
                let header_value = |name: &str| -> Option<String> {
                    head_raw
                        .split("\r\n")
                        .skip(1)
                        .filter_map(|line| line.split_once(':'))
                        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
                        .map(|(_, value)| value.trim().to_string())
                };
                let length = header_value("content-length")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body = buf[head_end..].to_vec();
                while body.len() < length {
                    let n = socket.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                body.truncate(length.min(body.len()));
                let (status, out) = if !head.contains("authorization: bearer test-token") {
                    ("401 Unauthorized", vec![])
                } else if method == "get" && path.ends_with("/attempts/0/epochs/0") {
                    // La clé invalide doit être rejetée par le contrôleur après authentification.
                    ("400 Bad Request", vec![])
                } else if method == "put" && path.contains("/job-fail/") {
                    ("404 Not Found", vec![])
                } else if method == "put" && path.starts_with("/api/checkpoints/") {
                    let expected = sha(&body);
                    let received = header_value("x-checkpoint-sha256");
                    assert_eq!(body.len(), length, "corps HTTP checkpoint incomplet");
                    assert_eq!(
                        received.as_deref(),
                        Some(expected.as_str()),
                        "le SHA-256 du header doit correspondre au corps HTTP"
                    );
                    blobs.lock().unwrap().insert(path, body);
                    ("201 Created", vec![])
                } else if method == "put" && path.starts_with("/api/files/") {
                    let expected = path.rsplit('/').next().unwrap_or_default().to_string();
                    let actual = sha(&body);
                    assert_eq!(
                        expected, actual,
                        "le hash du résultat doit correspondre à son contenu"
                    );
                    let size = body.len();
                    blobs.lock().unwrap().insert(path, body);
                    // Même contrat que FileUploadController : FileReceipt(key, sha256, sizeBytes).
                    let receipt = format!(
                        r#"{{"key":"{expected}","sha256":"{expected}","sizeBytes":{size}}}"#
                    )
                    .into_bytes();
                    ("201 Created", receipt)
                } else if method == "put" {
                    ("404 Not Found", vec![])
                } else {
                    match blobs.lock().unwrap().get(&path) {
                        Some(data) => ("200 OK", data.clone()),
                        None => ("404 Not Found", vec![]),
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    out.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&out).await.unwrap();
            });
        }
    });
    format!("http://{addr}")
}

fn command(id: &str, payload: SP) -> pb::ServerCommand {
    pb::ServerCommand {
        command_id: id.into(),
        payload: Some(payload),
    }
}

/// Lance `launch` et attend `Finished`, en acquittant comme le vrai serveur.
async fn run(
    launch: pb::LaunchJob,
    blobs: Blobs,
) -> (Vec<pb::AgentMessage>, pb::Finished, tempfile::TempDir) {
    std::env::set_var("AGENT_SIMULATE", "1");
    let tmp = tempfile::tempdir().unwrap();
    let storage = http(blobs).await;
    let mut launch = Some(launch);
    let (addr, received) = mock_server::start(Box::new(move |m| match &m.payload {
        Some(AP::Register(_)) => vec![
            mock_server::registered(1, 3),
            command("launch-1", SP::Launch(launch.take().unwrap_or_default())),
        ],
        Some(AP::Progress(_)) | None => vec![],
        Some(_) => vec![command(
            "",
            SP::Ack(pb::Ack {
                message_id: m.message_id.clone(),
            }),
        )],
    }))
    .await;
    let mut cfg = fakes::test_config(tmp.path(), &format!("http://{addr}"));
    cfg.storage_url = storage;
    cfg.validate_storage = true;
    let store_cfg = cfg.clone();
    let agent = tokio::spawn(agent_runtime::run(cfg));
    let finished = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let found = received
                .lock()
                .unwrap()
                .iter()
                .find_map(|m| match &m.payload {
                    Some(AP::Finished(f)) => Some(f.clone()),
                    _ => None,
                });
            if let Some(f) = found {
                break f;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Finished non reçu");
    tokio::time::sleep(Duration::from_millis(500)).await;
    agent.abort();
    use rust_agent::application::ports::PersistencePort;
    assert!(
        fakes::open_store(&store_cfg)
            .outbox_pending()
            .unwrap()
            .is_empty(),
        "les Ack doivent vider l'outbox"
    );
    let messages = received.lock().unwrap().clone();
    (messages, finished, tmp)
}

fn checkpoint_epochs(messages: &[pb::AgentMessage]) -> Vec<i32> {
    let mut seen = Vec::new();
    for m in messages {
        if let Some(AP::CheckpointSaved(c)) = &m.payload {
            if !seen.contains(&c.epoch) {
                seen.push(c.epoch);
            }
        }
    }
    seen
}

/// 8 epochs de 0,5 s avec un bail de 3 s : sans les Ack, le job serait tué (FENCED).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn predefined_job_runs_to_success() {
    let blobs = Blobs::default();
    let launch = pb::LaunchJob {
        job_id: "job-1".into(),
        attempt_id: 1,
        job_type: "MNIST_TRAIN".into(),
        params: Some(pb::JobParams {
            epochs: 8,
            learning_rate: 0.01,
            batch_size: 32,
        }),
        ..Default::default()
    };
    let (messages, finished, tmp) = run(launch, blobs.clone()).await;
    assert_eq!(finished.outcome, pb::Outcome::Succeeded as i32);
    assert_eq!(finished.accuracy, 0.95);
    assert_eq!(finished.last_checkpoint_epoch, 8);
    assert_eq!(checkpoint_epochs(&messages), (1..=8).collect::<Vec<_>>());
    assert!(blobs
        .lock()
        .unwrap()
        .contains_key("/api/checkpoints/job-1/attempts/1/epochs/8"));
    assert!(
        tmp.path()
            .join("agent-data/work/job-1/1/checkpoints/epoch_8.pth")
            .exists(),
        "le modèle final doit rester disponible localement"
    );
    assert!(
        finished.result_sha256.len() == 64,
        "le SHA-256 du résultat final doit être transmis dans Finished"
    );
    assert!(
        blobs
            .lock()
            .unwrap()
            .contains_key(&format!("/api/files/{}", finished.result_sha256)),
        "le résultat final doit être envoyé au stockage central"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resumes_from_server_checkpoint() {
    let blobs = Blobs::default();
    let checkpoint = br#"{"epoch": 2}"#.to_vec();
    blobs.lock().unwrap().insert(
        "/api/checkpoints/job-2/attempts/1/epochs/2".into(),
        checkpoint.clone(),
    );
    let launch = pb::LaunchJob {
        job_id: "job-2".into(),
        attempt_id: 2,
        job_type: "MNIST_TRAIN".into(),
        params: Some(pb::JobParams {
            epochs: 4,
            learning_rate: 0.01,
            batch_size: 32,
        }),
        resume_from_epoch: 2,
        resume_checkpoint_key: "job-2/attempts/1/epochs/2".into(),
        resume_checkpoint_sha256: sha(&checkpoint),
        ..Default::default()
    };
    let (messages, finished, _tmp) = run(launch, blobs).await;
    assert_eq!(finished.outcome, pb::Outcome::Succeeded as i32);
    assert_eq!(checkpoint_epochs(&messages), vec![3, 4]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn user_job_downloads_code_and_dataset() {
    fn zip(name: &str, content: &str) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.finish().unwrap().into_inner()
    }
    let code = zip(
        "src/train.py",
        "import json\nassert json.load(open('job.json'))['mine'] == 7\n\
         assert open('data/digits/a.txt').read() == 'ok'\nprint('DONE accuracy=0.5', flush=True)\n",
    );
    let data = zip("a.txt", "ok");
    let blobs = Blobs::default();
    let file = |bytes: &[u8], kind: pb::FileKind, name: &str| pb::JobFile {
        key: sha(bytes),
        sha256: sha(bytes),
        size_bytes: bytes.len() as i64,
        kind: kind as i32,
        name: name.into(),
    };
    let launch = pb::LaunchJob {
        job_id: "job-3".into(),
        attempt_id: 1,
        entrypoint: "src/train.py".into(),
        config_json: r#"{"mine": 7}"#.into(),
        files: vec![
            file(&code, pb::FileKind::Code, "code"),
            file(&data, pb::FileKind::Dataset, "digits"),
        ],
        ..Default::default()
    };
    for bytes in [code, data] {
        blobs
            .lock()
            .unwrap()
            .insert(format!("/api/files/{}", sha(&bytes)), bytes);
    }
    let (_, finished, _tmp) = run(launch, blobs).await;
    assert_eq!(
        finished.outcome,
        pb::Outcome::Succeeded as i32,
        "{}",
        finished.error
    );
    assert_eq!(finished.accuracy, 0.5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn checkpoint_upload_404_fails_job_instead_of_reporting_success() {
    let blobs = Blobs::default();
    let launch = pb::LaunchJob {
        job_id: "job-fail".into(),
        attempt_id: 1,
        job_type: "MNIST_TRAIN".into(),
        params: Some(pb::JobParams {
            epochs: 3,
            learning_rate: 0.01,
            batch_size: 32,
        }),
        ..Default::default()
    };

    let (_, finished, tmp) = run(launch, blobs).await;
    assert_eq!(finished.outcome, pb::Outcome::Failed as i32);
    assert!(
        finished.error.contains("dépôt du checkpoint impossible"),
        "erreur inattendue : {}",
        finished.error
    );
    let local_checkpoint = tmp
        .path()
        .join("agent-data/work/job-fail/1/checkpoints/epoch_1.pth");
    assert!(
        local_checkpoint.exists(),
        "le checkpoint local doit être conservé après un HTTP 404"
    );
}
