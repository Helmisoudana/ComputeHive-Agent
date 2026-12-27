//! Adaptateur ProcessRunnerPort : lance `python <entrypoint> --config job.json [--resume ...]`.
use super::log_tail::{next_line, LogTail};
use super::process_manager::kill_tree;
use super::stdout_parser::parse_line;
use crate::application::ports::{ProcessEvent, ProcessRunnerPort, ProcessSpec, RunningProcess};
use anyhow::{Context, Result};
use async_trait::async_trait;
use std::{
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::BufReader, process::Command, sync::mpsc};
use tracing::debug;

pub const TRIGGER_FILE: &str = "TRIGGER_CHECKPOINT";

pub struct PythonRunner {
    _default_python: String,
}

impl PythonRunner {
    pub fn new(python: String) -> Self {
        Self {
            _default_python: python,
        }
    }
}

#[async_trait]
impl ProcessRunnerPort for PythonRunner {
    async fn spawn(&self, spec: &ProcessSpec) -> Result<RunningProcess> {
        let mut cmd = Command::new(&spec.python);
        cmd.arg(&spec.entrypoint)
            .args(&spec.arguments)
            .arg("--config")
            .arg("job.json");
        if spec.resume {
            cmd.arg("--resume").arg("checkpoints/latest.pth");
        }
        cmd.current_dir(&spec.work_dir).envs(&spec.env);
        if !spec.gpu_indices.is_empty() {
            let g: Vec<String> = spec.gpu_indices.iter().map(|i| i.to_string()).collect();
            cmd.env("CUDA_VISIBLE_DEVICES", g.join(","));
        }
        cmd.env("PYTHONUNBUFFERED", "1")
            // Windows : sans cela, les pipes utilisent la page de code locale (cp1252).
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0); // pgid == pid : kill_tree peut tuer tout le groupe

        // les secrets de l'agent ne doivent pas être visibles du script
        cmd.env_remove("COMPUTEHIVE_AGENTS_TOKEN")
            .env_remove("AGENT_TICKET_SECRET");

        let mut child = cmd
            .spawn()
            .with_context(|| format!("lancement de {}", spec.python.display()))?;
        let pid = child.id();
        let stdout = child.stdout.take().context("stdout")?;
        let stderr = child.stderr.take().context("stderr")?;
        let (tx, rx) = mpsc::channel::<ProcessEvent>(256);

        let log = Arc::new(Mutex::new(LogTail::default())); // stdout + stderr
        let err = Arc::new(Mutex::new(LogTail::default())); // stderr seul

        // stdout -> événements
        let tx_out = tx.clone();
        let log_out = log.clone();
        let out_task = tokio::spawn(async move {
            let mut r = BufReader::new(stdout);
            while let Some(s) = next_line(&mut r).await {
                debug!("py: {s}");
                log_out.lock().unwrap().push(&s);
                if let Some(ev) = parse_line(&s) {
                    if tx_out.send(ev).await.is_err() {
                        break;
                    }
                }
            }
        });

        let (log_err, err_only) = (log.clone(), err.clone());
        let err_task = tokio::spawn(async move {
            let mut r = BufReader::new(stderr);
            while let Some(s) = next_line(&mut r).await {
                log_err.lock().unwrap().push(&s);
                err_only.lock().unwrap().push(&s);
            }
        });

        // attente de fin : `Exited` part APRÈS le dernier événement stdout
        tokio::spawn(async move {
            let status = tokio::select! {
                s = child.wait() => s.ok(),
                // le superviseur a disparu : ne jamais laisser un entraînement orphelin
                _ = tx.closed() => {
                    if let Some(p) = pid { kill_tree(p); }
                    let _ = child.wait().await;
                    return;
                }
            };
            // Un petit-fils peut garder stdout ouvert : on n'attend pas indéfiniment.
            let mut out_task = out_task;
            if tokio::time::timeout(Duration::from_secs(5), &mut out_task)
                .await
                .is_err()
            {
                out_task.abort();
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), err_task).await;
            let stderr_tail = err.lock().unwrap().last(30);
            let log_tail = log.lock().unwrap().last(usize::MAX);
            let _ = tx
                .send(ProcessEvent::Exited {
                    success: status.map(|s| s.success()).unwrap_or(false),
                    code: status.and_then(|s| s.code()),
                    stderr_tail,
                    log_tail,
                })
                .await;
        });

        Ok(RunningProcess { pid, events: rx })
    }

    fn kill_tree(&self, pid: u32) {
        kill_tree(pid);
    }

    async fn request_checkpoint(&self, work_dir: &Path) -> Result<()> {
        tokio::fs::write(work_dir.join(TRIGGER_FILE), b"1").await?;
        Ok(())
    }

    async fn clear_checkpoint_request(&self, work_dir: &Path) {
        let _ = tokio::fs::remove_file(work_dir.join(TRIGGER_FILE)).await;
    }
}
