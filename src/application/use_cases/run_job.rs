//! Supervision d'une tentative : préparation, exécution, checkpoints, arrêt, fencing, résultat.
//! Toute l'interaction avec le système passe par les ports (runner, workspace, transfer, store).
use crate::application::context::{AppContext, JobCtl};
use crate::application::ports::*;
use crate::application::use_cases::{resume_job, save_checkpoint, transfer_artifact};
use crate::domain::*;
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{mpsc, Semaphore},
    time::{sleep_until, Instant},
};
use tracing::{error, info, warn};

struct Rep {
    ok: bool,
    step: i64,
}

struct Exit {
    success: bool,
    code: Option<i32>,
    stderr_tail: String,
}

async fn at(d: Option<Instant>) {
    match d {
        Some(d) => sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

pub async fn run_job(ctx: Arc<AppContext>, l: LaunchJob, mut ctl: mpsc::Receiver<JobCtl>) {
    let jref = JobRef {
        job_id: l.job_id.clone(),
        attempt_id: l.attempt_id,
        fencing_token: l.fencing_token,
    };
    let outcome = match execute(&ctx, &l, &jref, &mut ctl).await {
        Ok(o) => o,
        Err(e) => {
            error!("job {} échoué: {e:#}", l.job_id);
            JobOutcome::failed(format!("{e:#}"))
        }
    };
    info!(
        "job {} terminé: {} {}",
        l.job_id, outcome.status, outcome.message
    );

    // Un job en échec garde son répertoire pour diagnostic ; les autres sont nettoyés.
    if outcome.status != "failed" {
        ctx.workspace.remove_job_dir(&l.job_id, l.attempt_id).await;
    }
    let _ = ctx.store.job_remove(&l.job_id);
    for s in l.sources.iter().chain(l.resume.iter()) {
        let _ = ctx.store.artifact_pin(&s.sha256, false);
    }
    // IMPORTANT : libérer l'emplacement AVANT d'annoncer la fin. Sinon, si le serveur relance tout
    // de suite une nouvelle tentative, elle est rejetée (`other_attempt_running` / `busy`).
    ctx.release_job(&l.job_id, l.attempt_id);
    ctx.durable(AgentMsg::Finished {
        job: jref,
        status: outcome.status,
        message: outcome.message,
        result: outcome.result,
    });
}

async fn prepare(ctx: &Arc<AppContext>, l: &LaunchJob, job_dir: &Path) -> Result<()> {
    transfer_artifact::fetch_sources(ctx, l, job_dir).await?;
    if let Some(r) = &l.resume {
        resume_job::install(ctx, l, r, job_dir).await?;
    }
    ctx.workspace.write_job_config(job_dir, l).await
}

async fn execute(
    ctx: &Arc<AppContext>,
    l: &LaunchJob,
    jref: &JobRef,
    ctl: &mut mpsc::Receiver<JobCtl>,
) -> Result<JobOutcome> {
    let job_dir = ctx
        .workspace
        .create_job_dir(&l.job_id, l.attempt_id)
        .await?;
    let mut rec = JobRecord {
        job_id: l.job_id.clone(),
        attempt_id: l.attempt_id,
        fencing_token: l.fencing_token,
        pid: None,
        status: JobStatus::Preparing.as_str().into(),
        epoch: 0,
        step: 0,
        checkpoint_sha: None,
    };
    ctx.store.job_save(&rec)?;

    // ---- préparation (téléchargements + vérification des hashes), interruptible
    {
        let prep = prepare(ctx, l, &job_dir);
        tokio::pin!(prep);
        loop {
            tokio::select! {
                r = &mut prep => { r?; break; }
                c = ctl.recv() => match c {
                    Some(JobCtl::Stop { reason, .. }) => return Ok(JobOutcome::new("stopped", reason)),
                    Some(JobCtl::Fence) | None => {
                        return Ok(JobOutcome::new("fenced", "lease expiré pendant la préparation"))
                    }
                    Some(JobCtl::Checkpoint) => {}
                }
            }
        }
    }

    // ---- lancement du processus
    let spec = ProcessSpec {
        work_dir: job_dir.clone(),
        entrypoint: safe_rel(&l.entrypoint)?,
        arguments: l.arguments.clone(),
        env: l.env.clone(),
        gpu_indices: l.gpu_indices.clone(),
        resume: l.resume.is_some(),
    };
    let mut proc = ctx
        .runner
        .spawn(&spec)
        .await
        .context("lancement de python")?;
    let pid = proc.pid;
    rec.pid = pid;
    rec.status = JobStatus::Running.as_str().into();
    ctx.store.job_save(&rec)?;
    info!("job {} lancé (pid {:?})", l.job_id, pid);

    let (rep_tx, mut rep_rx) = mpsc::channel::<Rep>(16);
    let sem = Arc::new(Semaphore::new(1)); // réplications séquentielles, dans l'ordre
    let local_ckpts: Arc<Mutex<VecDeque<PathBuf>>> = Arc::new(Mutex::new(VecDeque::new()));

    let mut exit: Option<Exit> = None;
    let mut events_open = true;
    let mut ctl_open = true;
    let mut pending = 0usize;
    let mut stop_reason: Option<String> = None;
    let mut kill_after_ckpt = false;
    let mut trigger_step = 0i64;
    let mut last_step = 0i64;
    let mut stop_deadline: Option<Instant> = None;
    let runtime_deadline = (l.max_runtime_secs > 0)
        .then(|| Instant::now() + Duration::from_secs(l.max_runtime_secs as u64));
    let mut timed_out = false;
    let mut fenced = false;
    let mut done: Option<Option<String>> = None;

    let kill = |why: &str| {
        if let Some(p) = pid {
            warn!("job {}: arrêt du processus {p} ({why})", l.job_id);
            ctx.runner.kill_tree(p);
        }
    };

    while exit.is_none() || pending > 0 {
        tokio::select! {
            ev = proc.events.recv(), if events_open => match ev {
                None => {
                    events_open = false;
                    if exit.is_none() {
                        exit = Some(Exit { success: false, code: None, stderr_tail: "canal d'événements fermé sans code de sortie".into() });
                    }
                }
                Some(ProcessEvent::Progress { epoch, step, loss }) => {
                    last_step = step;
                    ctx.volatile(AgentMsg::Progress { job: jref.clone(), epoch, step, loss });
                }
                Some(ProcessEvent::Checkpoint { epoch, step, path }) => {
                    pending += 1;
                    let (ctx2, sink, jref2, dir2, local2, rep_tx2, sem2, rec2) = (
                        ctx.clone(), l.sink.clone(), jref.clone(), job_dir.clone(),
                        local_ckpts.clone(), rep_tx.clone(), sem.clone(), rec.clone(),
                    );
                    tokio::spawn(async move {
                        let _p = sem2.acquire().await;
                        let r = save_checkpoint::replicate(&ctx2, &sink, &jref2, &dir2, epoch, step, &path, &local2, rec2).await;
                        let ok = match r {
                            Ok(()) => true,
                            Err(e) => { error!("réplication du checkpoint {step} échouée: {e:#}"); false }
                        };
                        let _ = rep_tx2.send(Rep { ok, step }).await;
                    });
                }
                Some(ProcessEvent::Done { result }) => { done = Some(result); }
                Some(ProcessEvent::Exited { success, code, stderr_tail }) => {
                    exit = Some(Exit { success, code, stderr_tail });
                }
            },
            rep = rep_rx.recv(), if pending > 0 => {
                pending -= 1;
                if let Some(r) = rep {
                    if kill_after_ckpt && r.ok && r.step >= trigger_step && exit.is_none() {
                        kill("checkpoint avant arrêt confirmé");
                    }
                }
            },
            c = ctl.recv(), if ctl_open => match c {
                None => ctl_open = false,
                Some(JobCtl::Checkpoint) => { let _ = ctx.runner.request_checkpoint(&job_dir).await; }
                Some(JobCtl::Fence) => {
                    fenced = true;
                    stop_reason.get_or_insert_with(|| "fenced".to_string());
                    if exit.is_none() { kill("fencing"); }
                }
                Some(JobCtl::Stop { reason, checkpoint_first }) => {
                    if exit.is_none() {
                        stop_reason.get_or_insert(reason);
                        if checkpoint_first {
                            if !kill_after_ckpt {
                                kill_after_ckpt = true;
                                trigger_step = last_step;
                                let _ = ctx.runner.request_checkpoint(&job_dir).await;
                                stop_deadline = Some(Instant::now() + Duration::from_secs(ctx.cfg.stop_checkpoint_timeout_secs));
                            }
                        } else {
                            kill("stop demandé");
                        }
                    }
                }
            },
            _ = at(stop_deadline), if stop_deadline.is_some() => {
                warn!("job {}: checkpoint avant arrêt non obtenu à temps, arrêt forcé", l.job_id);
                stop_deadline = None;
                if exit.is_none() { kill("délai de checkpoint dépassé"); }
            },
            _ = at(runtime_deadline), if exit.is_none() && runtime_deadline.is_some() && !timed_out => {
                timed_out = true;
                kill("durée maximale dépassée");
            },
        }
    }

    ctx.runner.clear_checkpoint_request(&job_dir).await;
    let exit = exit.expect("boucle terminée => exit défini");

    if fenced {
        return Ok(JobOutcome::new(
            "fenced",
            "lease expiré / token obsolète, processus arrêté",
        ));
    }
    if exit.success {
        if let Some(res) = done {
            let artifact = match res {
                Some(rel) => {
                    let id = format!("result-{}-{}", jref.job_id, jref.attempt_id);
                    let (sha, size, holder) = transfer_artifact::upload(
                        ctx,
                        &l.sink,
                        jref,
                        &job_dir,
                        &rel,
                        "result",
                        id.clone(),
                    )
                    .await
                    .context("envoi du résultat")?;
                    Some(ResultArtifact {
                        artifact_id: id,
                        sha256: sha,
                        size_bytes: size,
                        holder_agent_id: holder,
                    })
                }
                None => None,
            };
            return Ok(JobOutcome::completed(artifact));
        }
    }
    if let Some(r) = stop_reason {
        return Ok(JobOutcome::new("stopped", r));
    }
    if timed_out {
        return Ok(JobOutcome::failed("durée maximale dépassée"));
    }
    Ok(JobOutcome::failed(format!(
        "code={:?} done_signal={} stderr:\n{}",
        exit.code,
        done.is_some(),
        exit.stderr_tail
    )))
}
