//! Domain errors for `agent-bridge`.

use thiserror::Error;

/// Error domain for all agent-bridge operations.
#[derive(Debug, Error)]
pub enum AgentError {
    /// Failure connecting to or interacting with the MCP Unix domain socket.
    #[error("MCP error: {0}")]
    Mcp(String),

    /// I/O failure communicating over sockets or process pipes.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Missing or unavailable system capability.
    #[error("Service unavailable: {0}")]
    Unavailable(String),

    /// Invalid request parameters.
    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    /// HTTP client failure.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// LLM inference or backend error.
    #[error("LLM error: {0}")]
    Llm(String),
}

/// Convenience result alias for agent-bridge operations.
pub type Result<T> = std::result::Result<T, AgentError>;
