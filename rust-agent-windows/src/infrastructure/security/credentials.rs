// Validation minimale des secrets locaux : ne jamais journaliser leur contenu.
pub fn validate_secret(secret: &str) -> bool {
    !secret.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_secret() {
        assert!(!validate_secret(""));
        assert!(!validate_secret("   "));
    }

    #[test]
    fn accepts_configured_secret() {
        assert!(validate_secret("configured-local-secret"));
    }
}
