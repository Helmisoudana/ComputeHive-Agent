#[path = "../fakes/mod.rs"]
mod fakes;

use rust_agent::application::context::JobCtl;
use rust_agent::application::use_cases::{launch_job, stop_job};
use rust_agent::domain::*;
use rust_agent::infrastructure::p2p::transfer::{sign_ticket, verify_ticket, TicketClaims};
use std::collections::HashMap;
use tokio::sync::mpsc;

fn launch(job: &str, attempt: i64, gpus: Vec<u32>) -> LaunchJob {
    LaunchJob {
        command_id: format!("cmd-{job}-{attempt}"),
        job_id: job.into(),
        attempt_id: attempt,
        fencing_token: 1,
        lease_ms: 30_000,
        job_type: "MNIST_TRAIN".into(),
        total_epochs: 1,
        learning_rate: 0.01,
        batch_size: 8,
        entrypoint: String::new(),
        config_json: String::new(),
        files: vec![],
        arguments: vec![],
        env: HashMap::new(),
        gpu_indices: gpus,
        resume: None,
        max_runtime_secs: 0,
    }
}

#[tokio::test]
async fn admission_rules() {
    let d = tempfile::tempdir().unwrap();
    let cfg = fakes::test_config(d.path(), "http://127.0.0.1:1");
    let ctx = fakes::build_ctx(&cfg).await;
    let (tx, _rx) = mpsc::channel(4);

    assert_eq!(
        launch_job::admit(&ctx, &launch("a", 1, vec![]), tx.clone()),
        Ok(true)
    );
    // même tentative relancée : idempotent
    assert_eq!(
        launch_job::admit(&ctx, &launch("a", 1, vec![]), tx.clone()),
        Ok(false)
    );
    // autre tentative du même job
    assert_eq!(
        launch_job::admit(&ctx, &launch("a", 2, vec![]), tx.clone()),
        Err("other_attempt_running".to_string())
    );
    // max_jobs = 1
    assert_eq!(
        launch_job::admit(&ctx, &launch("b", 1, vec![]), tx.clone()),
        Err("busy".to_string())
    );
    // libération de l'emplacement => un autre job passe
    ctx.release_job("a", 1);
    assert_eq!(
        launch_job::admit(&ctx, &launch("b", 1, vec![]), tx.clone()),
        Ok(true)
    );
}

#[tokio::test]
async fn release_ignores_other_attempts() {
    let d = tempfile::tempdir().unwrap();
    let cfg = fakes::test_config(d.path(), "http://127.0.0.1:1");
    let ctx = fakes::build_ctx(&cfg).await;
    let (tx, _rx) = mpsc::channel(4);
    launch_job::admit(&ctx, &launch("a", 5, vec![]), tx).unwrap();
    ctx.release_job("a", 4); // ancienne tentative : ne doit pas libérer la nouvelle
    assert_eq!(ctx.active_refs().len(), 1);
    ctx.release_job("a", 5);
    assert!(ctx.active_refs().is_empty());
}

#[tokio::test]
async fn gpu_requests_are_rejected_without_gpu() {
    let d = tempfile::tempdir().unwrap();
    let cfg = fakes::test_config(d.path(), "http://127.0.0.1:1");
    let ctx = fakes::build_ctx(&cfg).await;
    if ctx.info.gpus.is_empty() {
        let (tx, _rx) = mpsc::channel(4);
        assert_eq!(
            launch_job::admit(&ctx, &launch("g", 1, vec![0]), tx),
            Err("no_gpu".to_string())
        );
    }
}

#[tokio::test]
async fn lease_expiry_selects_jobs() {
    let d = tempfile::tempdir().unwrap();
    let cfg = fakes::test_config(d.path(), "http://127.0.0.1:1");
    let ctx = fakes::build_ctx(&cfg).await;
    let (tx, mut rx) = mpsc::channel(4);
    launch_job::admit(&ctx, &launch("a", 1, vec![]), tx).unwrap(); // lease 30 s
    assert!(stop_job::expired_jobs(&ctx, 29_000).is_empty());
    let exp = stop_job::expired_jobs(&ctx, 31_000);
    assert_eq!(exp.len(), 1);
    exp[0].1.try_send(JobCtl::Fence).unwrap();
    assert!(matches!(rx.recv().await, Some(JobCtl::Fence)));
}

#[test]
fn ticket_roundtrip_and_tampering() {
    let claims = TicketClaims {
        op: "GET".into(),
        job_id: "j".into(),
        attempt_id: 1,
        artifact_id: None,
        sha256: None,
        exp: i64::MAX / 2,
    };
    let t = sign_ticket("secret", &claims).unwrap();
    assert_eq!(verify_ticket("secret", &t).unwrap().job_id, "j");
    assert!(verify_ticket("autre-secret", &t).is_err(), "mauvais secret");
    let mut bad = t.clone();
    bad.push('0');
    assert!(verify_ticket("secret", &bad).is_err(), "signature altérée");
    let expired = TicketClaims { exp: 1, ..claims };
    let t2 = sign_ticket("secret", &expired).unwrap();
    assert!(verify_ticket("secret", &t2).is_err(), "ticket expiré");
}
