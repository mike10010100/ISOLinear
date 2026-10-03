//! MCP Unix domain socket client connecting to `sensor-array`.

use crate::error::{AgentError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// Default socket path format for `sensor-array`.
const DEFAULT_SOCKET_NAME: &str = "sensor-array.sock";

/// MCP JSON-RPC 2.0 Request structure.
#[derive(Debug, Serialize)]
struct JsonRpcRequest<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    params: Value,
}

/// MCP JSON-RPC 2.0 Response structure.
#[derive(Debug, Deserialize)]
struct JsonRpcResponse {
    #[allow(dead_code)]
    jsonrpc: String,
    #[allow(dead_code)]
    id: Option<u64>,
    result: Option<Value>,
    error: Option<JsonRpcError>,
}

#[derive(Debug, Deserialize)]
struct JsonRpcError {
    #[allow(dead_code)]
    code: i64,
    message: String,
}

/// Client for communicating with the `sensor-array` daemon over a Unix domain socket.
#[derive(Debug, Clone)]
pub struct McpClient {
    socket_path: PathBuf,
}

impl McpClient {
    /// Discovers the sensor-array socket from the environment or default XDG runtime directory.
    #[must_use]
    pub fn new() -> Self {
        let socket_path = std::env::var_os("SENSOR_ARRAY_SOCKET").map_or_else(
            || {
                let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(
                    || {
                        use std::os::unix::fs::MetadataExt;
                        let uid = std::fs::metadata("/proc/self").map_or(1000, |m| m.uid());
                        PathBuf::from(format!("/run/user/{uid}"))
                    },
                    PathBuf::from,
                );
                runtime_dir.join(DEFAULT_SOCKET_NAME)
            },
            PathBuf::from,
        );

        Self { socket_path }
    }

    /// Creates an `McpClient` targeting an explicit socket path.
    #[must_use]
    pub fn with_path<P: AsRef<Path>>(path: P) -> Self {
        Self {
            socket_path: path.as_ref().to_path_buf(),
        }
    }

    /// Verifies if the MCP socket currently exists.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.socket_path.exists()
    }

    /// Invokes an MCP tool call on the `sensor-array` daemon.
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<Value> {
        let stream = UnixStream::connect(&self.socket_path).await.map_err(|e| {
            AgentError::Mcp(format!(
                "Failed to connect to sensor-array socket at '{}': {e}",
                self.socket_path.display()
            ))
        })?;

        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);

        let request = JsonRpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method: "tools/call",
            params: serde_json::json!({
                "name": name,
                "arguments": arguments,
            }),
        };

        let mut req_bytes = serde_json::to_vec(&request)?;
        req_bytes.push(b'\n');

        writer.write_all(&req_bytes).await?;
        writer.flush().await?;

        let mut line = String::new();
        reader.read_line(&mut line).await?;

        if line.trim().is_empty() {
            return Err(AgentError::Mcp(
                "Received empty response from sensor-array socket".to_string(),
            ));
        }

        let resp: JsonRpcResponse = serde_json::from_str(&line)?;
        if let Some(err) = resp.error {
            return Err(AgentError::Mcp(err.message));
        }

        let result = resp
            .result
            .ok_or_else(|| AgentError::Mcp("Missing result in MCP response".to_string()))?;

        // Extract inner text from MCP tool result content array if present
        if let Some(content) = result.get("content").and_then(|c| c.as_array()) {
            if let Some(first) = content.first() {
                if let Some(text) = first.get("text").and_then(|t| t.as_str()) {
                    // Try parsing the text content as JSON; fallback to raw string value
                    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                        return Ok(parsed);
                    }
                    return Ok(Value::String(text.to_string()));
                }
            }
        }

        Ok(result)
    }

    /// Lists the available tools exposed by the `sensor-array` daemon.
    pub async fn list_tools(&self) -> Result<Vec<Value>> {
        let stream = UnixStream::connect(&self.socket_path).await.map_err(|e| {
            AgentError::Mcp(format!(
                "Failed to connect to sensor-array socket at '{}': {e}",
                self.socket_path.display()
            ))
        })?;

        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);

        let request = JsonRpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method: "tools/list",
            params: serde_json::json!({}),
        };

        let mut req_bytes = serde_json::to_vec(&request)?;
        req_bytes.push(b'\n');

        writer.write_all(&req_bytes).await?;
        writer.flush().await?;

        let mut line = String::new();
        reader.read_line(&mut line).await?;

        if line.trim().is_empty() {
            return Err(AgentError::Mcp(
                "Received empty response from sensor-array socket".to_string(),
            ));
        }

        let resp: JsonRpcResponse = serde_json::from_str(&line)?;
        if let Some(err) = resp.error {
            return Err(AgentError::Mcp(err.message));
        }

        let tools = resp
            .result
            .and_then(|r| r.get("tools").cloned())
            .and_then(|t| t.as_array().cloned())
            .unwrap_or_default();

        Ok(tools)
    }
}

impl Default for McpClient {
    fn default() -> Self {
        Self::new()
    }
}
