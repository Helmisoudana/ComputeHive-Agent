use rust_agent::application::ports::*;
use rust_agent::domain::*;
use rust_agent::infrastructure::storage::sqlite_repository::SqliteStore;

fn store(dir: &std::path::Path) -> SqliteStore {
    std::fs::create_dir_all(dir.join("cache")).unwrap();
    SqliteStore::open(&dir.join("agent.db"), dir.join("cache")).unwrap()
}

fn art(sha: &str, kind: &str, origin: &str, pinned: bool, size: u64, job: &str) -> ArtifactRow {
    ArtifactRow {
        sha256: sha.into(),
        kind: kind.into(),
        job_id: job.into(),
        size,
        origin: origin.into(),
        pinned,
    }
}

#[test]
fn outbox_pending_until_acked() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    let env = Envelope::new(AgentMsg::CommandAck {
        command_id: "c".into(),
        accepted: true,
        reason: String::new(),
    });
    s.outbox_push(&env).unwrap();
    s.outbox_push(&env).unwrap(); // idempotent
    assert_eq!(s.outbox_pending().unwrap().len(), 1);
    s.outbox_ack(&env.message_id).unwrap();
    assert!(s.outbox_pending().unwrap().is_empty());
}

#[test]
fn command_results_are_idempotent_records() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    assert!(s.command_result("c1").unwrap().is_none());
    s.command_record("c1", "launch", "true:").unwrap();
    assert_eq!(s.command_result("c1").unwrap().as_deref(), Some("true:"));
}

#[test]
fn jobs_roundtrip() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    let r = JobRecord {
        job_id: "j".into(),
        attempt_id: 3,
        fencing_token: 9,
        pid: Some(42),
        status: "running".into(),
        epoch: 1,
        step: 10,
        checkpoint_sha: None,
    };
    s.job_save(&r).unwrap();
    let all = s.jobs_all().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].attempt_id, all[0].fencing_token, all[0].pid),
        (3, 9, Some(42))
    );
    s.job_remove("j").unwrap();
    assert!(s.jobs_all().unwrap().is_empty());
}

#[test]
fn evict_only_removes_unpinned_cached_artifacts() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    s.artifact_register(&art("a", "dataset", "cached", false, 100, "j"))
        .unwrap();
    s.artifact_register(&art("b", "dataset", "cached", true, 100, "j"))
        .unwrap();
    s.artifact_register(&art("c", "script", "published", true, 100, ""))
        .unwrap();
    s.evict(100, 250).unwrap();
    let left: Vec<String> = s
        .artifacts_list()
        .unwrap()
        .into_iter()
        .map(|a| a.sha256)
        .collect();
    assert!(
        !left.contains(&"a".to_string()),
        "l'artefact non épinglé doit être évincé"
    );
    assert!(left.contains(&"b".to_string()) && left.contains(&"c".to_string()));
}

#[test]
fn prune_keeps_only_two_latest_checkpoints_per_job() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    for i in 0..4 {
        s.artifact_register(&art(
            &format!("ck{i}"),
            "checkpoint",
            "received",
            true,
            10,
            "job",
        ))
        .unwrap();
    }
    s.artifact_register(&art("other", "checkpoint", "received", true, 10, "autre"))
        .unwrap();
    s.prune_checkpoints("job", 2).unwrap();
    let mut left: Vec<String> = s
        .artifacts_list()
        .unwrap()
        .into_iter()
        .map(|a| a.sha256)
        .collect();
    left.sort();
    assert_eq!(left, vec!["ck2", "ck3", "other"]);
}
