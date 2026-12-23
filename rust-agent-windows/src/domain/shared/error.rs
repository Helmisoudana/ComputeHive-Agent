#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("invalid identifier: {0}")]
    InvalidIdentifier(String),
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("invalid state transition: {0}")]
    InvalidTransition(String),
    #[error("artifact hash is invalid")]
    InvalidArtifactHash,
}
