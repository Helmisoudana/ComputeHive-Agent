//! Prépare un environnement Python isolé par job si un requirements.txt est fourni.
use anyhow::{bail, Context, Result};
use super::process_manager::kill_tree;
use crate::infrastructure::storage::filesystem::clear_readonly_tree;
use std::{
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Sous Windows, PyPI ne fournit PyTorch qu'en version CPU ; les versions CUDA sont sur cet index.
const TORCH_CUDA_INDEX: &str = "https://download.pytorch.org/whl/cu126";
const TORCH_PACKAGES: [&str; 3] = ["torch", "torchvision", "torchaudio"];

/// Tue l'arbre de processus si l'attente est abandonnée (arrêt du job, délai dépassé).
/// Sous Windows, le `python.exe` d'un venv n'est qu'un lanceur : le tuer seul laisserait pip
/// continuer et verrouiller `.venv`.
struct KillTreeOnDrop(Option<u32>);

impl Drop for KillTreeOnDrop {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            kill_tree(pid);
        }
    }
}

async fn run(cmd: &mut Command) -> Result<Output> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Une dépendance peut exécuter du code à l'installation : elle ne doit pas voir les secrets.
        .env_remove("COMPUTEHIVE_AGENTS_TOKEN")
        .env_remove("AGENT_TICKET_SECRET")
        .env("PYTHONUTF8", "1")
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let mut guard = KillTreeOnDrop(child.id());
    let output = timeout(INSTALL_TIMEOUT, child.wait_with_output())
        .await
        .context("délai dépassé (30 minutes)")??;
    guard.0 = None;
    Ok(output)
}

fn pip_install(python: &Path) -> Command {
    let mut cmd = Command::new(python);
    cmd.args(["-m", "pip", "install", "--disable-pip-version-check"])
        .args(["--no-input", "--retries", "2", "--timeout", "30"]);
    cmd
}

/// Lignes PyTorch du requirements.txt. Vide si le fichier choisit lui-même son index.
fn torch_requirements(requirements: &str) -> Vec<String> {
    let lines = || {
        requirements
            .lines()
            .map(|l| l.split(" #").next().unwrap_or("").trim())
    };
    let index_options = ["--index-url", "--extra-index-url", "-i "];
    if lines().any(|l| index_options.iter().any(|o| l.starts_with(o))) {
        return Vec::new();
    }
    lines()
        .filter(|l| {
            let name = l
                .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .next()
                .unwrap_or("");
            TORCH_PACKAGES.iter().any(|p| name.eq_ignore_ascii_case(p))
        })
        .map(str::to_string)
        .collect()
}

async fn has_nvidia_gpu() -> bool {
    run(Command::new("nvidia-smi").arg("-L"))
        .await
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
}

/// Installe d'abord PyTorch CUDA : `pip install -r` le trouve ensuite déjà satisfait.
/// Un échec n'est pas bloquant, l'installation normale prend le relais.
async fn install_cuda_torch(python: &Path, requirements: &Path) {
    let text = tokio::fs::read_to_string(requirements)
        .await
        .unwrap_or_default();
    let packages = torch_requirements(&text);
    if packages.is_empty() || !has_nvidia_gpu().await {
        return;
    }
    let mut cmd = pip_install(python);
    cmd.arg("--index-url").arg(TORCH_CUDA_INDEX).args(&packages);
    match run(&mut cmd).await {
        Ok(o) if o.status.success() => tracing::info!("PyTorch CUDA installé : {packages:?}"),
        Ok(o) => tracing::warn!(
            "PyTorch CUDA indisponible pour {packages:?}, version de PyPI utilisée : {}",
            tail(&String::from_utf8_lossy(&o.stderr), 2_000)
        ),
        Err(e) => tracing::warn!("PyTorch CUDA non installé, version de PyPI utilisée : {e:#}"),
    }
}

/// Cherche le fichier de dépendances à la racine du code utilisateur, puis à la racine du job.
pub fn requirements_file(job_dir: &Path) -> Option<PathBuf> {
    [
        job_dir.join("code/requirements.txt"),
        job_dir.join("requirements.txt"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Retourne le Python du venv si requirements.txt existe, sinon l'interpréteur global configuré.
pub async fn prepare(job_dir: &Path, base_python: &str) -> Result<PathBuf> {
    // Le mode simulé du script MNIST n'importe pas torch/torchvision.
    // Éviter l'installation de ces paquets lourds pendant les tests d'intégration.
    if std::env::var("AGENT_SIMULATE").as_deref() == Ok("1") {
        tracing::info!("AGENT_SIMULATE=1 : installation Python ignorée");
        return Ok(PathBuf::from(base_python));
    }

    let Some(requirements) = requirements_file(job_dir) else {
        return Ok(PathBuf::from(base_python));
    };

    // Chemin absolu : le script est lancé depuis le répertoire du job, pas depuis celui de l'agent.
    let venv_dir = std::path::absolute(job_dir)?.join(".venv");
    let output = run(Command::new(base_python).arg("-m").arg("venv").arg(&venv_dir))
        .await
        .context("impossible de créer le venv Python (module venv absent ?)")?;
    if !output.status.success() {
        bail!(
            "création du venv échouée : {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let python = if cfg!(windows) {
        venv_dir.join("Scripts").join("python.exe")
    } else {
        venv_dir.join("bin").join("python")
    };

    if cfg!(windows) {
        install_cuda_torch(&python, &requirements).await;
    }

    let output = run(pip_install(&python).arg("-r").arg(&requirements))
        .await
        .context("impossible d'installer les dépendances avec pip")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        bail!(
            "pip install a échoué (code {:?})\nstdout:\n{}\nstderr:\n{}",
            output.status.code(),
            tail(&stdout, 8_000),
            tail(&stderr, 8_000)
        );
    }
    Ok(python)
}

fn tail(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars()
            .rev()
            .take(max_chars)
            .collect::<String>()
            .chars()
            .rev()
            .collect()
    }
}

/// Nettoyage ciblé : ne supprime jamais les checkpoints, le code ou les datasets.
pub fn cleanup(job_dir: &Path) {
    let path = job_dir.join(".venv");
    if !path.exists() {
        return;
    }
    clear_readonly_tree(&path);
    // Windows garde les fichiers verrouillés un court instant après la mort du processus.
    let attempts = if cfg!(windows) { 10 } else { 1 };
    for attempt in 1..=attempts {
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {
                tracing::info!("environnement Python supprimé : {}", path.display());
                return;
            }
            Err(e) if attempt == attempts => {
                tracing::warn!("impossible de supprimer le venv {}: {e}", path.display());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn detects_requirements_in_code_or_job_root() {
        let tmp = tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("code")).unwrap();
        std::fs::write(tmp.path().join("code/requirements.txt"), "numpy\n").unwrap();
        assert_eq!(
            requirements_file(tmp.path()),
            Some(tmp.path().join("code/requirements.txt"))
        );
    }

    #[test]
    fn cleanup_removes_only_virtual_environment() {
        let tmp = tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".venv/bin")).unwrap();
        std::fs::write(tmp.path().join(".venv/bin/python"), "fake").unwrap();
        std::fs::write(tmp.path().join("job.json"), "{}").unwrap();
        cleanup(tmp.path());
        assert!(!tmp.path().join(".venv").exists());
        assert!(tmp.path().join("job.json").exists());
    }

    #[test]
    fn finds_torch_lines_unless_the_file_sets_its_index() {
        let text = "# torch\nnumpy\ntorch>=2.2  # gpu\nTorchVision\ntorchmetrics==1.0\n";
        assert_eq!(torch_requirements(text), ["torch>=2.2", "TorchVision"]);
        assert!(torch_requirements("--index-url https://exemple\ntorch\n").is_empty());
    }

    #[tokio::test]
    #[ignore = "télécharge un paquet depuis PyPI"]
    async fn installs_requirements_in_the_job_venv_then_removes_it() {
        let tmp = tempdir().unwrap();
        std::fs::write(tmp.path().join("requirements.txt"), "six\n").unwrap();
        let base = if cfg!(windows) { "python" } else { "python3" };
        let python = prepare(tmp.path(), base).await.unwrap();
        assert!(python.is_absolute() && python.starts_with(tmp.path()));
        let out = run(Command::new(&python).args(["-c", "import six; print(six.__file__)"]))
            .await
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains(".venv"));
        cleanup(tmp.path());
        assert!(!tmp.path().join(".venv").exists());
    }

    /// Un job arrêté pendant l'installation ne doit laisser ni processus ni `.venv` verrouillé.
    #[tokio::test]
    async fn abandoned_install_leaves_no_process_and_venv_can_be_removed() {
        let tmp = tempdir().unwrap();
        let venv = tmp.path().join(".venv");
        let base = if cfg!(windows) { "python" } else { "python3" };
        let created = run(Command::new(base).args(["-m", "venv", "--without-pip"]).arg(&venv))
            .await
            .unwrap();
        assert!(created.status.success());
        let python = if cfg!(windows) {
            venv.join("Scripts/python.exe")
        } else {
            venv.join("bin/python")
        };
        let script = "import time\nf = open('ticks', 'a')\nwhile True:\n    f.write('x'); f.flush(); time.sleep(0.05)";
        let mut cmd = Command::new(python);
        cmd.args(["-c", script]).current_dir(&venv);
        assert!(timeout(Duration::from_secs(3), run(&mut cmd)).await.is_err());

        let ticks = || std::fs::metadata(venv.join("ticks")).unwrap().len();
        let before = ticks();
        assert!(before > 0, "le processus doit avoir démarré");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(ticks(), before, "un processus écrit encore");
        cleanup(tmp.path());
        assert!(!venv.exists());
    }
}
