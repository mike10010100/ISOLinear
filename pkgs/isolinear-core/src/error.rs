use thiserror::Error;

pub type Result<T, E = IsolinearError> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum IsolinearError {
    #[error("Security policy violation: {0}")]
    SecurityViolation(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("Not found: {0}")]
    NotFound(String),
}
