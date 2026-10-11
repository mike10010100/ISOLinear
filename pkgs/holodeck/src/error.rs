//! Domain error types for the `holodeck` execution engine.
//!
//! Follows the Rust Best Practices Blueprint for typed, zero-panic error handling.

use thiserror::Error;

/// Result alias for fallible operations within `holodeck`.
pub type Result<T, E = HolodeckError> = std::result::Result<T, E>;

/// Error variants encountered during sandboxed execution or `MicroVM` simulation.
#[derive(Debug, Error)]
pub enum HolodeckError {
    /// Bubblewrap binary (`bwrap`) was not located.
    #[error("Bubblewrap binary not found: {0}")]
    BubblewrapNotFound(String),

    /// Sandbox setup or process execution failed.
    #[error("Sandbox execution error: {0}")]
    SandboxExecution(String),

    /// Nix derivation build for the `MicroVM` failed.
    #[error("Nix MicroVM build error: {0}")]
    VmBuild(String),

    /// `MicroVM` execution or boot simulation failed.
    #[error("MicroVM simulation error: {0}")]
    VmExecution(String),

    /// Operation timed out before completion.
    #[error("Operation timed out: {0}")]
    Timeout(String),

    /// General I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    /// Invalid configuration or parameters.
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    /// Security policy violation, such as forbidden host path access.
    #[error("Security policy violation: {0}")]
    SecurityViolation(String),

    /// Git worktree operation failed.
    #[error("Git worktree error: {0}")]
    Worktree(String),
}

impl From<isolinear_core::IsolinearError> for HolodeckError {
    fn from(err: isolinear_core::IsolinearError) -> Self {
        match err {
            isolinear_core::IsolinearError::SecurityViolation(s) => Self::SecurityViolation(s),
            isolinear_core::IsolinearError::Io(e) => Self::Io(e),
            isolinear_core::IsolinearError::Serialization(e) => Self::Json(e),
            isolinear_core::IsolinearError::InvalidConfig(s)
            | isolinear_core::IsolinearError::NotFound(s) => Self::InvalidConfig(s),
        }
    }
}
