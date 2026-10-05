//! Error types and result definitions for `sensor-array`.
//!
//! Follows the Rust Best Practices Blueprint for zero-panic error propagation.

use thiserror::Error;

/// Result alias for fallible operations within `sensor-array`.
pub type Result<T, E = SensorError> = std::result::Result<T, E>;

/// Domain errors encountered during sensor collection, IPC, or MCP serving.
#[derive(Debug, Error)]
pub enum SensorError {
    /// D-Bus subsystem communication error.
    #[error("D-Bus communication error: {0}")]
    Dbus(#[from] zbus::Error),

    /// Hyprland compositor IPC error.
    #[error("Hyprland IPC error: {0}")]
    Hyprland(String),

    /// JSON-RPC protocol error.
    #[error("JSON-RPC error (code {code}): {message}")]
    JsonRpc {
        /// JSON-RPC numeric error code.
        code: i32,
        /// Human-readable error description.
        message: String,
    },

    /// JSON serialization or deserialization failure.
    #[error("JSON serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Low-level I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// An operation timed out.
    #[error("Operation timed out: {0}")]
    Timeout(String),

    /// An invalid request or argument was passed.
    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    /// An underlying system service is unavailable.
    #[error("Service unavailable: {0}")]
    ServiceUnavailable(String),

    /// Timeline database error.
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),
}

impl From<isolinear_core::IsolinearError> for SensorError {
    fn from(err: isolinear_core::IsolinearError) -> Self {
        match err {
            isolinear_core::IsolinearError::SecurityViolation(s) => Self::InvalidRequest(s),
            isolinear_core::IsolinearError::Io(e) => Self::Io(e),
            isolinear_core::IsolinearError::Serialization(e) => Self::Serialization(e),
            isolinear_core::IsolinearError::InvalidConfig(s) => Self::InvalidRequest(s),
            isolinear_core::IsolinearError::NotFound(s) => Self::InvalidRequest(s),
        }
    }
}
