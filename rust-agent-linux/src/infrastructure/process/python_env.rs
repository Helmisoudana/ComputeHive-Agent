//! Prépare un environnement Python isolé par job si un requirements.txt est fourni.
use anyhow::{bail, Context, Result};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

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

    let venv_dir = job_dir.join(".venv");
    let mut create = Command::new(base_python);
    create
        .arg("-m")
        .arg("venv")
        .arg(&venv_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = timeout(INSTALL_TIMEOUT, create.output())
        .await
        .context("création du venv : délai dépassé")?
        .context("impossible de créer le venv Python (module venv absent ?) ")?;
    if !output.status.success() {
        bail!(
            "création du venv échouée : {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(windows)]
    let python = venv_dir.join("Scripts").join("python.exe");
    #[cfg(not(windows))]
    let python = venv_dir.join("bin").join("python");

    let mut install = Command::new(&python);
    install
        .arg("-m")
        .arg("pip")
        .arg("install")
        .arg("--disable-pip-version-check")
        .arg("--no-input")
        .arg("--retries")
        .arg("2")
        .arg("--timeout")
        .arg("30")
        .arg("-r")
        .arg(&requirements)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = timeout(INSTALL_TIMEOUT, install.output())
        .await
        .context("installation pip : délai dépassé (30 minutes)")?
        .context("impossible de lancer pip")?;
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
    if path.exists() {
        if let Err(e) = std::fs::remove_dir_all(&path) {
            tracing::warn!("impossible de supprimer le venv {}: {e}", path.display());
        } else {
            tracing::info!("environnement Python supprimé : {}", path.display());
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
}
