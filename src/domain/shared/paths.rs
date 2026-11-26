//! Validation pure des identifiants et chemins venant du serveur (jamais de confiance aveugle).
use super::error::DomainError;
use std::path::{Component, Path, PathBuf};

/// Identifiant utilisable comme nom de répertoire (pas de `/`, pas de `..`).
pub fn safe_component(s: &str) -> Result<String, DomainError> {
    if s.is_empty()
        || s == "."
        || s == ".."
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(DomainError::InvalidIdentifier(s.to_string()));
    }
    Ok(s.to_string())
}

/// Chemin relatif strict : refuse absolu, `..`, `.` et préfixes.
pub fn safe_rel(s: &str) -> Result<PathBuf, DomainError> {
    let p = Path::new(s);
    if s.is_empty() || p.is_absolute() {
        return Err(DomainError::InvalidPath(s.to_string()));
    }
    for c in p.components() {
        if !matches!(c, Component::Normal(_)) {
            return Err(DomainError::InvalidPath(s.to_string()));
        }
    }
    Ok(p.to_path_buf())
}

/// Nom de fichier simple (dernier composant) ; refuse vide et `..`.
pub fn safe_file_name(s: &str) -> Result<String, DomainError> {
    Path::new(s)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty() && n != "..")
        .ok_or_else(|| DomainError::InvalidPath(s.to_string()))
}
