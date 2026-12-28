//! Supervision d'une tentative : préparation, exécution, checkpoints, arrêt, fencing, résultat.
//! Toute l'interaction avec le système passe par les ports (runner, workspace, transfer, store).
use crate::application::context::{AppContext, JobCtl};
use crate::application::ports::*;
use crate::application::use_cases::{launch_job, resume_job, save_checkpoint, transfer_artifact};
use crate::domain::*;
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{sleep_until, Instant},
};
use tracing::{error, info, warn};

struct Rep {
    ok: bool,
    epoch: i32,
    path: String,
    error: Option<String>,
}

struct Exit {
    success: bool,
    code: Option<i32>,
    stderr_tail: String,
    log_tail: String,
}

/// `STOPPED` est réservé aux ordres du serveur ; l'arrêt de l'agent est une interruption.
fn stop_status(reason: &str) -> &'static str {
    if reason == "agent_shutdown" {
        "interrupted"
    } else {
        "stopped"
    }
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
    let last_epoch = Arc::new(AtomicI32::new(l.resume.as_ref().map_or(0, |r| r.epoch)));
    let mut outcome = match execute(&ctx, &l, &jref, &mut ctl, &last_epoch).await {
        Ok(o) => o,
        Err(e) => {
            error!("job {} échoué: {e:#}", l.job_id);
            JobOutcome::failed(format!("{e:#}"))
        }
    };
    outcome.last_checkpoint_epoch = last_epoch.load(Ordering::SeqCst);
    info!(
        "job {} terminé: {} {}",
        l.job_id, outcome.status, outcome.message
    );

    // IMPORTANT : libérer l'emplacement AVANT d'annoncer la fin. Sinon, si le serveur relance tout
    // de suite une nouvelle tentative, elle est rejetée (`other_attempt_running` / `busy`).
    let _ = ctx.store.job_remove(&l.job_id);
    ctx.release_job(&l.job_id, l.attempt_id);

    // Le résultat final doit être persisté dans l'outbox avant tout nettoyage local.
    let finished_persisted = ctx.durable(AgentMsg::Finished {
        job: jref,
        status: outcome.status.clone(),
        message: outcome.message.clone(),
        accuracy: outcome.accuracy,
        last_checkpoint_epoch: outcome.last_checkpoint_epoch,
        log_tail: outcome.log_tail.clone(),
        result_key: outcome.result_key.clone().unwrap_or_default(),
        result_sha256: outcome.result_sha256.clone().unwrap_or_default(),
        result_size_bytes: outcome.result_size_bytes,
    });

    // Un job en échec garde son répertoire pour diagnostic ; les autres ne sont nettoyés
    // qu'une fois le message Finished réellement écrit dans l'outbox.
    // Conserver le workspace si le job a produit un résultat final téléversé.
    // Le dernier checkpoint peut également rester utile au diagnostic si aucun résultat final
    // n’a été annoncé par le script.
    let keep_result = outcome.status == "completed"
        && (outcome.message.starts_with("result:") || outcome.last_checkpoint_epoch > 0);
    if finished_persisted && outcome.status != "failed" && !keep_result {
        ctx.workspace.remove_job_dir(&l.job_id, l.attempt_id).await;
    } else if !finished_persisted {
        warn!(
            "job {} : Finished non persisté dans l'outbox ; répertoire local conservé",
            l.job_id
        );
    }
}

async fn prepare(ctx: &Arc<AppContext>, l: &LaunchJob, job_dir: &Path) -> Result<PathBuf> {
    let entrypoint = if l.is_user_job() {
        transfer_artifact::fetch_files(ctx, l, job_dir).await?;
        Path::new("code").join(safe_rel(&l.entrypoint)?)
    } else {
        let script = launch_job::builtin_script(&ctx.cfg.scripts_dir, &l.job_type)
            .with_context(|| format!("aucun script pour {}", l.job_type))?;
        let installed = ctx.workspace.install_script(&script, job_dir).await?;
        // Les scripts prédéfinis peuvent embarquer un requirements.txt à côté du script.
        if let Some(parent) = script.parent() {
            let source_requirements = parent.join("requirements.txt");
            if source_requirements.is_file() {
                tokio::fs::copy(source_requirements, job_dir.join("requirements.txt"))
                    .await
                    .context("copie du requirements.txt prédéfini")?;
            }
        }
        installed
    };
    if let Some(r) = &l.resume {
        resume_job::install(ctx, l, r, job_dir).await?;
    }
    ctx.workspace.write_job_config(job_dir, l).await?;
    Ok(entrypoint)
}

async fn execute(
    ctx: &Arc<AppContext>,
    l: &LaunchJob,
    jref: &JobRef,
    ctl: &mut mpsc::Receiver<JobCtl>,
    last_epoch: &Arc<AtomicI32>,
) -> Result<JobOutcome> {
    let job_dir = ctx
        .workspace
        .create_job_dir(&l.job_id, l.attempt_id)
        .await?;
    // Drop garanti sur tous les retours (échec pip, stop, timeout, erreur Python).
    struct VenvCleanup(PathBuf);
    impl Drop for VenvCleanup {
        fn drop(&mut self) {
            crate::infrastructure::process::python_env::cleanup(&self.0);
        }
    }
    let _venv_cleanup = VenvCleanup(job_dir.clone());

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
    let entrypoint;
    {
        let prep = prepare(ctx, l, &job_dir);
        tokio::pin!(prep);
        loop {
            tokio::select! {
                r = &mut prep => match r {
                    Ok(path) => { entrypoint = path; break; }
                    Err(e) => {
                        // Réseau/HTTP temporaire : le scheduler peut réattribuer le job.
                        // Erreur définitive (404, 401, script absent, ZIP invalide...) : FAILED.
                        let status = if crate::infrastructure::storage::http_storage::is_retryable_error(&e) {
                            "interrupted"
                        } else {
                            "failed"
                        };
                        return Ok(JobOutcome::new(status, format!("préparation: {e:#}")));
                    }
                },
                c = ctl.recv() => match c {
                    Some(JobCtl::Stop { reason, .. }) => return Ok(JobOutcome::new(stop_status(&reason), reason)),
                    Some(JobCtl::Fence) | None => {
                        return Ok(JobOutcome::new("fenced", "lease expiré pendant la préparation"))
                    }
                    Some(JobCtl::Checkpoint) => {}
                }
            }
        }
    }

    // ---- environnement Python isolé (installation des requirements avant l'entraînement)
    let python = {
        let setup = crate::infrastructure::process::python_env::prepare(&job_dir, &ctx.cfg.python);
        tokio::pin!(setup);
        loop {
            tokio::select! {
                result = &mut setup => break result.context("préparation des dépendances Python")?,
                command = ctl.recv() => match command {
                    Some(JobCtl::Stop { reason, .. }) => return Ok(JobOutcome::new(stop_status(&reason), reason)),
                    Some(JobCtl::Fence) | None => return Ok(JobOutcome::new("fenced", "lease expiré pendant l'installation des dépendances")),
                    Some(JobCtl::Checkpoint) => {}
                }
            }
        }
    };

    // ---- lancement du processus
    let spec = ProcessSpec {
        python,
        work_dir: job_dir.clone(),
        entrypoint,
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

    let (rep_tx, mut rep_rx) = mpsc::channel::<Rep>(256);
    let (checkpoint_tx, mut checkpoint_rx) = mpsc::channel::<(i32, String)>(256);
    let local_ckpts: Arc<Mutex<VecDeque<PathBuf>>> = Arc::new(Mutex::new(VecDeque::new()));

    // Un seul worker consomme la file FIFO. Des tâches spawnées séparément avec un
    // Semaphore(1) ne garantissent pas l'ordre d'acquisition : une epoch récente
    // pouvait être déposée avant une epoch plus ancienne.
    let worker_ctx = ctx.clone();
    let worker_jref = jref.clone();
    let worker_job_dir = job_dir.clone();
    let worker_local = local_ckpts.clone();
    let worker_last_epoch = last_epoch.clone();
    let worker_rec = rec.clone();
    let checkpoint_worker = tokio::spawn(async move {
        while let Some((epoch, path)) = checkpoint_rx.recv().await {
            let result = save_checkpoint::replicate(
                &worker_ctx,
                &worker_jref,
                &worker_job_dir,
                epoch,
                &path,
                &worker_local,
                &worker_last_epoch,
                worker_rec.clone(),
            )
            .await;

            let (ok, error) = match result {
                Ok(()) => (true, None),
                Err(e) => {
                    let message = format!("{e:#}");
                    error!("dépôt du checkpoint epoch {epoch} échoué: {message}");
                    (false, Some(message))
                }
            };

            if rep_tx
                .send(Rep {
                    ok,
                    epoch,
                    path,
                    error,
                })
                .await
                .is_err()
            {
                break;
            }
        }
    });

    let mut exit: Option<Exit> = None;
    let mut events_open = true;
    let mut ctl_open = true;
    let mut pending = 0usize;
    // Les checkpoints échoués restent sur disque et sont retentés une fois
    // après la fin des réplications déjà en vol.
    let mut failed_checkpoints: Vec<(i32, String, String)> = Vec::new();
    let mut stop_reason: Option<String> = None;
    let mut kill_after_ckpt = false;
    let mut trigger_epoch = 0i32;
    let mut current_epoch = 0i32;
    let mut stop_deadline: Option<Instant> = None;
    let runtime_deadline = (l.max_runtime_secs > 0)
        .then(|| Instant::now() + Duration::from_secs(l.max_runtime_secs as u64));
    let mut timed_out = false;
    let mut fenced = false;
    let mut done: Option<(f64, Option<String>)> = None;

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
                        exit = Some(Exit { success: false, code: None, stderr_tail: "canal d'événements fermé sans code de sortie".into(), log_tail: String::new() });
                    }
                }
                Some(ProcessEvent::Progress { epoch, total, loss }) => {
                    current_epoch = epoch;
                    let total = if l.total_epochs > 0 { l.total_epochs } else { total.unwrap_or(0) };
                    // Le serveur refuse une perte absente ou non finie, et une epoch au-delà du total.
                    if let Some(loss) = loss.filter(|v| v.is_finite()) {
                        let epoch = if total > 0 { epoch.clamp(0, total) } else { epoch.max(0) };
                        let percent = if total > 0 { 100.0 * f64::from(epoch) / f64::from(total) } else { 0.0 };
                        ctx.volatile(AgentMsg::Progress { job: jref.clone(), epoch, total_epochs: total, loss, percent });
                    }
                }
                Some(ProcessEvent::Checkpoint { epoch, path }) => {
                    pending += 1;
                    if checkpoint_tx.send((epoch, path.clone())).await.is_err() {
                        pending -= 1;
                        let reason = "worker de réplication des checkpoints arrêté".to_string();
                        failed_checkpoints.push((epoch, path, reason));
                        if exit.is_none() {
                            kill("worker checkpoint indisponible");
                        }
                    }
                }
                Some(ProcessEvent::Done { accuracy, result }) => {
                    done = Some((accuracy.filter(|v| v.is_finite()).unwrap_or(0.0), result));
                }
                Some(ProcessEvent::Exited { success, code, stderr_tail, log_tail }) => {
                    exit = Some(Exit { success, code, stderr_tail, log_tail });
                }
            },
            rep = rep_rx.recv(), if pending > 0 => {
                pending -= 1;

                if let Some(r) = rep {
                    if !r.ok {
                        let detail = r.error.unwrap_or_else(|| "erreur inconnue".into());
                        warn!(
                            "checkpoint epoch {} conservé localement pour une dernière tentative : {}",
                            r.epoch, detail
                        );
                        failed_checkpoints.push((r.epoch, r.path, detail));

                        if exit.is_none() {
                            kill("échec du dépôt du checkpoint");
                        }
                    }

                    if kill_after_ckpt
                        && r.ok
                        && r.epoch >= trigger_epoch
                        && exit.is_none()
                    {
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
                                trigger_epoch = current_epoch;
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

    // pending == 0 signifie que chaque élément envoyé a reçu son résultat.
    // Fermer la file puis joindre le worker avant la dernière tentative séquentielle.
    drop(checkpoint_tx);
    if let Err(e) = checkpoint_worker.await {
        warn!("worker checkpoint terminé anormalement: {e}");
    }

    ctx.runner.clear_checkpoint_request(&job_dir).await;
    let exit = exit.expect("boucle terminée => exit défini");

    // Dernière tentative séquentielle. Si une epoch plus récente a déjà été confirmée,
    // l'ancienne est supersédée et n'a plus besoin d'être déposée.
    failed_checkpoints.sort_by_key(|(epoch, _, _)| *epoch);
    let mut checkpoint_failure: Option<String> = None;
    for (epoch, rel, original_error) in failed_checkpoints {
        if epoch <= last_epoch.load(Ordering::SeqCst) {
            continue;
        }

        match save_checkpoint::replicate(
            ctx,
            jref,
            &job_dir,
            epoch,
            &rel,
            &local_ckpts,
            last_epoch,
            rec.clone(),
        )
        .await
        {
            Ok(()) => {
                info!("checkpoint epoch {epoch} confirmé lors de la dernière tentative");
            }
            Err(retry_error) => {
                checkpoint_failure.get_or_insert_with(|| {
                    format!(
                        "dépôt du checkpoint impossible (epoch {epoch}): première erreur: {original_error}; dernière tentative: {retry_error:#}"
                    )
                });
            }
        }
    }

    // Un échec de réplication doit prévaloir sur FENCED/STOPPED : sinon le nettoyage
    // supprimerait le seul exemplaire local du checkpoint non répliqué.
    if let Some(reason) = checkpoint_failure {
        let mut outcome = JobOutcome::failed(reason);
        outcome.log_tail = exit.log_tail;
        return Ok(outcome);
    }
    if fenced {
        return Ok(JobOutcome::new(
            "fenced",
            "lease expiré / token obsolète, processus arrêté",
        ));
    }
    if exit.success {
        if let Some((accuracy, result)) = done {
            let mut outcome = JobOutcome::completed(accuracy);
            // DONE result=... est prioritaire. Si le script n'annonce pas de résultat,
            // le dernier checkpoint conservé devient le modèle final téléchargeable.
            let result_path = if let Some(rel) = result {
                Some(
                    ctx.workspace
                        .resolve(&job_dir, &rel)
                        .with_context(|| format!("chemin de résultat invalide: {rel}"))?,
                )
            } else {
                local_ckpts.lock().unwrap().back().cloned()
            };

            if let Some(path) = result_path {
                let metadata = tokio::fs::metadata(&path)
                    .await
                    .with_context(|| format!("résultat final absent: {}", path.display()))?;
                if !metadata.is_file() || metadata.len() == 0 {
                    anyhow::bail!(
                        "le résultat final est vide ou n'est pas un fichier: {}",
                        path.display()
                    );
                }
                let size = metadata.len();
                let sha = ctx.artifacts.hash_file(&path).await?;
                // Le fichier est envoyé au stockage central AVANT Finished. Le serveur
                // vérifiera lui-même l'empreinte et la taille avant de l'associer au job.
                ctx.storage
                    .upload_result(&path, &sha, size)
                    .await
                    .context("upload du résultat final vers ComputeHive")?;
                outcome.result_key = Some(sha.clone());
                outcome.result_sha256 = Some(sha.clone());
                outcome.result_size_bytes = size;
                outcome.message = format!("result:{sha}");
                info!(
                    "résultat final envoyé au serveur: sha256={sha}, size={size}, path={}",
                    path.display()
                );
            } else {
                warn!("job {} terminé sans DONE result=... ni checkpoint final; aucun résultat téléchargeable", l.job_id);
            }
            return Ok(outcome);
        }
    }
    if let Some(r) = stop_reason {
        return Ok(JobOutcome::new(stop_status(&r), r));
    }
    let message = if timed_out {
        "durée maximale dépassée".to_string()
    } else {
        format!(
            "code={:?} done_signal={} stderr:\n{}",
            exit.code,
            done.is_some(),
            exit.stderr_tail
        )
    };
    let mut outcome = JobOutcome::failed(message);
    outcome.log_tail = exit.log_tail;
    Ok(outcome)
}
