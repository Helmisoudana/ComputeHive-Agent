//! Adaptateur ProcessRunnerPort : lance `python <entrypoint> --config job.json [--resume ...]`.
use super::process_manager::kill_tree;
use super::stdout_parser::parse_line;
use crate::application::ports::{ProcessEvent, ProcessRunnerPort, ProcessSpec, RunningProcess};
use anyhow::{Context, Result};
use async_trait::async_trait;
use std::{
    collections::VecDeque,
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, BufReader},
    process::Command,
    sync::mpsc,
};
use tracing::debug;

pub const TRIGGER_FILE: &str = "TRIGGER_CHECKPOINT";

/// Ligne suivante, ou `None` à la fin du flux. Un octet non UTF-8 (console Windows en cp1252) est
/// remplacé : il ne doit pas interrompre la lecture et faire manquer `DONE`.
async fn next_line<R: AsyncBufRead + Unpin>(reader: &mut R) -> Option<String> {
    let mut buf = Vec::new();
    match reader.read_until(b'\n', &mut buf).await {
        Ok(n) if n > 0 => Some(
            String::from_utf8_lossy(&buf)
                .trim_end_matches(['\r', '\n'])
                .to_string(),
        ),
        _ => None,
    }
}

pub struct PythonRunner {
    python: String,
}

impl PythonRunner {
    pub fn new(python: String) -> Self {
        Self { python }
    }
}

#[async_trait]
impl ProcessRunnerPort for PythonRunner {
    async fn spawn(&self, spec: &ProcessSpec) -> Result<RunningProcess> {
        let mut cmd = Command::new(&self.python);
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
            .env("PYTHONUTF8", "1") // sorties et fichiers en UTF-8, aussi sous Windows
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0); // pgid == pid : kill_tree peut tuer tout le groupe

        let mut child = cmd
            .spawn()
            .with_context(|| format!("lancement de {}", self.python))?;
        let pid = child.id();
        let stdout = child.stdout.take().context("stdout")?;
        let stderr = child.stderr.take().context("stderr")?;
        let (tx, rx) = mpsc::channel::<ProcessEvent>(256);

        // stdout -> événements
        let tx_out = tx.clone();
        let out_task = tokio::spawn(async move {
            let mut r = BufReader::new(stdout);
            while let Some(s) = next_line(&mut r).await {
                debug!("py: {s}");
                if let Some(ev) = parse_line(&s) {
                    if tx_out.send(ev).await.is_err() {
                        break;
                    }
                }
            }
        });
        // stderr -> 30 dernières lignes pour le diagnostic
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        let tail2 = tail.clone();
        let err_task = tokio::spawn(async move {
            let mut r = BufReader::new(stderr);
            while let Some(s) = next_line(&mut r).await {
                let mut t = tail2.lock().unwrap();
                t.push_back(s);
                if t.len() > 30 {
                    t.pop_front();
                }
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
            let stderr_tail = tail
                .lock()
                .unwrap()
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let _ = tx
                .send(ProcessEvent::Exited {
                    success: status.map(|s| s.success()).unwrap_or(false),
                    code: status.and_then(|s| s.code()),
                    stderr_tail,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn non_utf8_output_does_not_stop_reading() {
        let mut out = &b"entra\xeenement\r\nDONE accuracy=0.5\r\n"[..];
        assert!(next_line(&mut out).await.is_some());
        assert_eq!(
            next_line(&mut out).await.as_deref(),
            Some("DONE accuracy=0.5")
        );
        assert_eq!(next_line(&mut out).await, None);
    }
}
