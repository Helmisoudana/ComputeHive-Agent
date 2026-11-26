//! Bout en bout : faux serveur gRPC (tonic) <-> agent <-> P2P (source + sink = l'agent lui-même) <-> vrai Python.
#[path = "../fakes/mod.rs"]
mod fakes;

use fakes::mock_server::{self, Received};
use rust_agent::application::ports::ArtifactPort;
use rust_agent::infrastructure::agent_runtime;
use rust_agent::infrastructure::grpc::pb::{
    self, agent_message::Payload as AP, server_message::Payload as SP,
};
use rust_agent::infrastructure::p2p::transfer::{sign_ticket, TicketClaims};
use rust_agent::infrastructure::storage::artifact_cache::FsArtifacts;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Script d'entraînement rapide respectant le contrat (PROGRESS / CHECKPOINT / DONE, --resume, --config).
const FAST_TRAIN: &str = r#"
import argparse, json, os, time
ap = argparse.ArgumentParser(); ap.add_argument("--config", required=True); ap.add_argument("--resume")
a = ap.parse_args(); cfg = json.load(open(a.config))
epoch, step = 0, 0
if a.resume and os.path.exists(a.resume):
    st = json.load(open(a.resume)); epoch, step = st["epoch"], st["step"]
os.makedirs("checkpoints", exist_ok=True)
def ckpt():
    p = f"checkpoints/ckpt_{step}.json"
    json.dump({"epoch": epoch, "step": step}, open(p + ".tmp", "w")); os.replace(p + ".tmp", p)
    print(f"CHECKPOINT epoch={epoch} step={step} path={p}", flush=True)
while epoch < cfg["total_epochs"]:
    for _ in range(20):
        step += 1; time.sleep(0.02)
        if step % 10 == 0: print(f"PROGRESS epoch={epoch} step={step} loss={1.0/(1+step):.4f}", flush=True)
        if step % 20 == 0: ckpt()
    epoch += 1
os.makedirs("results", exist_ok=True)
json.dump({"epoch": epoch, "step": step}, open("results/result.json", "w"))
print("DONE result=results/result.json", flush=True)
"#;

fn exp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 600
}

fn ticket(secret: &str, op: &str, job: &str, attempt: i64) -> String {
    sign_ticket(
        secret,
        &TicketClaims {
            op: op.into(),
            job_id: job.into(),
            attempt_id: attempt,
            artifact_id: None,
            sha256: None,
            exp: exp(),
        },
    )
    .unwrap()
}

struct Scenario {
    script_body: String,
    total_epochs: i32,
    /// contenu d'un checkpoint à publier et à utiliser pour reprendre
    resume_body: Option<String>,
    /// envoie StopJob(checkpoint_first) dès le premier PROGRESS
    stop_after_first_progress: bool,
    /// dès `Finished`, le serveur relance IMMÉDIATEMENT une tentative 2 du même job
    relaunch_on_finished: bool,
}

impl Scenario {
    fn new(script_body: &str, total_epochs: i32) -> Self {
        Self {
            script_body: script_body.into(),
            total_epochs,
            resume_body: None,
            stop_after_first_progress: false,
            relaunch_on_finished: false,
        }
    }
}

#[derive(Clone)]
struct LaunchFactory {
    secret: String,
    p2p_addr: String,
    script: rust_agent::domain::ArtifactSource,
    resume: Option<rust_agent::domain::ArtifactSource>,
    total_epochs: i32,
}

impl LaunchFactory {
    fn src(
        &self,
        s: &rust_agent::domain::ArtifactSource,
        job: &str,
        attempt: i64,
    ) -> pb::ArtifactSource {
        pb::ArtifactSource {
            artifact_id: s.artifact_id.clone(),
            agent_addr: s.agent_addr.clone(),
            sha256: s.sha256.clone(),
            size_bytes: s.size_bytes,
            ticket: ticket(&self.secret, "GET", job, attempt),
            kind: s.kind.clone(),
            file_name: s.file_name.clone(),
        }
    }

    fn launch(&self, job: &str, attempt: i64, cmd: &str, agent_id: &str) -> pb::ServerMessage {
        pb::ServerMessage {
            payload: Some(SP::LaunchJob(pb::LaunchJob {
                command_id: cmd.into(),
                job_id: job.into(),
                attempt_id: attempt,
                fencing_token: 7 + attempt,
                lease_ms: 20_000,
                entrypoint: "train.py".into(),
                arguments: vec![],
                environment: Default::default(),
                gpu_indices: vec![],
                total_epochs: self.total_epochs,
                sources: vec![self.src(&self.script, job, attempt)],
                resume: self.resume.as_ref().map(|r| self.src(r, job, attempt)),
                sink: Some(pb::Sink {
                    agent_id: agent_id.into(),
                    addr: self.p2p_addr.clone(),
                    ticket: ticket(&self.secret, "PUT", job, attempt),
                }),
                max_runtime_secs: 120,
            })),
        }
    }
}

async fn run(sc: Scenario) -> Vec<pb::AgentMessage> {
    let tmp = tempfile::tempdir().unwrap();
    let job = "job1";
    let mut cfg = fakes::test_config(tmp.path(), "http://127.0.0.1:1");

    // --- publication de la source (script) et éventuellement du checkpoint de reprise, dans le cache de l'agent
    let store = fakes::open_store(&cfg);
    let arts = FsArtifacts::new(cfg.clone(), store.clone());
    let script_path = tmp.path().join("train.py");
    std::fs::write(&script_path, &sc.script_body).unwrap();
    let script = arts.publish(&script_path, "script").await.unwrap();
    let resume = if let Some(body) = &sc.resume_body {
        let p = tmp.path().join("resume_in.json");
        std::fs::write(&p, body).unwrap();
        Some(arts.publish(&p, "checkpoint").await.unwrap())
    } else {
        None
    };
    drop(arts);
    drop(store);

    let factory = LaunchFactory {
        secret: cfg.ticket_secret.clone(),
        p2p_addr: format!("127.0.0.1:{}", cfg.p2p_port()),
        script,
        resume,
        total_epochs: sc.total_epochs,
    };
    let (stop, relaunch) = (sc.stop_after_first_progress, sc.relaunch_on_finished);
    let (mut launched, mut stopped, mut relaunched) = (false, false, false);
    let mut agent_id = String::new();
    let f2 = factory.clone();

    let (addr, received): (_, Received) = mock_server::start(Box::new(move |m| {
        let mut out = vec![];
        match &m.payload {
            Some(AP::Register(r)) if !launched => {
                launched = true;
                agent_id = r.agent_id.clone();
                out.push(mock_server::registered(1000, 20_000));
                out.push(f2.launch(job, 1, "c1", &agent_id));
            }
            Some(AP::Progress(_)) if stop && !stopped => {
                stopped = true;
                out.push(pb::ServerMessage {
                    payload: Some(SP::StopJob(pb::StopJob {
                        command_id: "s1".into(),
                        job_id: job.into(),
                        attempt_id: 1,
                        reason: "cancelled".into(),
                        checkpoint_first: true,
                    })),
                });
            }
            Some(AP::Finished(_)) if relaunch && !relaunched => {
                relaunched = true;
                out.push(f2.launch(job, 2, "c2", &agent_id));
            }
            _ => {}
        }
        out
    }))
    .await;
    cfg.server_url = format!("http://127.0.0.1:{}", addr.port());

    let agent = tokio::spawn(agent_runtime::run(cfg));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        let (done, c2) = {
            let v = received.lock().unwrap();
            (
                v.iter()
                    .any(|m| matches!(&m.payload, Some(AP::Finished(_)))),
                v.iter()
                    .any(|m| matches!(&m.payload, Some(AP::CommandAck(a)) if a.command_id == "c2")),
            )
        };
        if done && (!relaunch || c2) {
            break;
        }
        if agent.is_finished() {
            panic!("l'agent s'est arrêté prématurément: {:?}", agent.await);
        }
        if tokio::time::Instant::now() > deadline {
            panic!("timeout ; messages reçus: {:#?}", received.lock().unwrap());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    agent.abort();
    let v = received.lock().unwrap().clone();
    v
}

fn finished(msgs: &[pb::AgentMessage]) -> pb::Finished {
    msgs.iter()
        .find_map(|m| match &m.payload {
            Some(AP::Finished(f)) => Some(f.clone()),
            _ => None,
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn job_runs_to_completion_and_reports_everything() {
    let msgs = run(Scenario::new(FAST_TRAIN, 2)).await;

    // 1. Register est bien le PREMIER message de la session
    assert!(
        matches!(msgs[0].payload, Some(AP::Register(_))),
        "Register doit être le premier message"
    );
    // 2. la commande est acquittée (acceptée)
    assert!(msgs.iter().any(
        |m| matches!(&m.payload, Some(AP::CommandAck(a)) if a.command_id == "c1" && a.accepted)
    ));
    // 3. progression
    let steps: Vec<i64> = msgs
        .iter()
        .filter_map(|m| match &m.payload {
            Some(AP::Progress(p)) => Some(p.step),
            _ => None,
        })
        .collect();
    assert!(steps.len() >= 3, "progress reçus: {steps:?}");
    // 4. checkpoints répliqués et annoncés avec un vrai sha256 + fencing token conservé
    let ckpts: Vec<&pb::CheckpointSaved> = msgs
        .iter()
        .filter_map(|m| match &m.payload {
            Some(AP::CheckpointSaved(c)) => Some(c),
            _ => None,
        })
        .collect();
    assert!(ckpts.len() >= 2, "checkpoints annoncés: {}", ckpts.len());
    for c in &ckpts {
        assert_eq!(c.sha256.len(), 64);
        assert_eq!(c.job.as_ref().unwrap().fencing_token, 8);
    }
    // 5. fin : completed + artefact résultat
    let f = finished(&msgs);
    assert_eq!(f.status, "completed", "message: {}", f.message);
    let r = f.result.expect("résultat attendu");
    assert_eq!(r.sha256.len(), 64);
    assert!(r.size_bytes > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_agent_registers_first_and_sends_heartbeats() {
    let tmp = tempfile::tempdir().unwrap();
    let (addr, received) = mock_server::start(Box::new(|m| match &m.payload {
        Some(AP::Register(_)) => vec![mock_server::registered(1000, 20_000)],
        _ => vec![],
    }))
    .await;
    let cfg = fakes::test_config(tmp.path(), &format!("http://127.0.0.1:{}", addr.port()));
    let agent = tokio::spawn(agent_runtime::run(cfg));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let n = received
            .lock()
            .unwrap()
            .iter()
            .filter(|m| matches!(m.payload, Some(AP::Heartbeat(_))))
            .count();
        if n >= 2 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "moins de 2 heartbeats reçus"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    agent.abort();
    let msgs = received.lock().unwrap();
    match &msgs[0].payload {
        Some(AP::Register(r)) => {
            assert!(!r.agent_id.is_empty());
            assert!(r.p2p_port > 0);
            assert!(r.active_jobs.is_empty());
        }
        other => panic!("le premier message doit être Register, reçu {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn job_resumes_from_checkpoint() {
    // checkpoint de départ : epoch 1, step 20 => le premier PROGRESS doit être au step 30, jamais 10
    let msgs = run(Scenario {
        resume_body: Some(r#"{"epoch": 1, "step": 20}"#.into()),
        ..Scenario::new(FAST_TRAIN, 2)
    })
    .await;
    let f = finished(&msgs);
    assert_eq!(f.status, "completed", "message: {}", f.message);
    let steps: Vec<i64> = msgs
        .iter()
        .filter_map(|m| match &m.payload {
            Some(AP::Progress(p)) => Some(p.step),
            _ => None,
        })
        .collect();
    assert!(!steps.is_empty());
    assert!(
        steps.iter().all(|s| *s > 20),
        "reprise attendue après le step 20, reçu {steps:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_with_checkpoint_first_saves_then_stops() {
    // examples/train.py (long) : on demande un arrêt avec checkpoint dès le premier PROGRESS
    let body =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/train.py")).unwrap();
    let msgs = run(Scenario {
        stop_after_first_progress: true,
        ..Scenario::new(&body, 100)
    })
    .await;
    let f = finished(&msgs);
    assert_eq!(f.status, "stopped", "message: {}", f.message);
    assert_eq!(f.message, "cancelled");
    assert!(msgs.iter().any(
        |m| matches!(&m.payload, Some(AP::CommandAck(a)) if a.command_id == "s1" && a.accepted)
    ));
    // un checkpoint a été annoncé AVANT la fin
    let pos_ckpt = msgs
        .iter()
        .position(|m| matches!(m.payload, Some(AP::CheckpointSaved(_))));
    let pos_fin = msgs
        .iter()
        .position(|m| matches!(m.payload, Some(AP::Finished(_))))
        .unwrap();
    assert!(
        pos_ckpt.is_some() && pos_ckpt.unwrap() < pos_fin,
        "checkpoint attendu avant Finished"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slot_is_released_before_finished_so_immediate_relaunch_is_accepted() {
    // Régression : Finished était annoncé AVANT la libération du slot => la tentative 2 envoyée
    // immédiatement par le serveur était rejetée (other_attempt_running).
    let msgs = run(Scenario {
        relaunch_on_finished: true,
        ..Scenario::new(FAST_TRAIN, 1)
    })
    .await;
    let ack = msgs
        .iter()
        .find_map(|m| match &m.payload {
            Some(AP::CommandAck(a)) if a.command_id == "c2" => Some(a.clone()),
            _ => None,
        })
        .expect("ACK de c2");
    assert!(ack.accepted, "relance rejetée: {}", ack.reason);
    assert_eq!(ack.reason, "");
}

// évite un warning d'import inutilisé selon la plateforme
#[allow(dead_code)]
fn _unused(_: Arc<Mutex<()>>) {}
