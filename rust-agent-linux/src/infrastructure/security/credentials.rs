// Stockage/lecture des secrets locaux : ne jamais journaliser le contenu.
pub fn validate_secret(secret: &str) -> bool {
    !secret.trim().is_empty()
}
