//! Model Context Protocol (MCP) data structures and JSON-RPC 2.0 framing.
//!
//! Follows standard MCP schemas for tools, requests, and structured responses.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A JSON-RPC 2.0 Request ID (can be numeric, string, or null).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    /// Numeric request identifier.
    Number(i64),
    /// String request identifier.
    String(String),
}

/// Incoming JSON-RPC message, distinguishing between requests with an ID and notifications.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcMessage {
    /// JSON-RPC version string (must be "2.0").
    pub jsonrpc: String,
    /// Optional identifier for request-response pairing. If omitted, message is a notification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<RequestId>,
    /// The RPC method being called.
    pub method: String,
    /// Optional parameters accompanying the method invocation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

/// JSON-RPC 2.0 Error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    /// Numeric error code conforming to JSON-RPC 2.0 standards.
    pub code: i32,
    /// Human-readable message explaining the failure.
    pub message: String,
    /// Optional additional error details or structured payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    /// Standard error: Invalid JSON was received by the server (-32700).
    #[must_use]
    pub fn parse_error(msg: impl Into<String>) -> Self {
        Self {
            code: -32700,
            message: msg.into(),
            data: None,
        }
    }

    /// Standard error: The JSON sent is not a valid Request object (-32600).
    #[must_use]
    pub fn invalid_request(msg: impl Into<String>) -> Self {
        Self {
            code: -32600,
            message: msg.into(),
            data: None,
        }
    }

    /// Standard error: The method does not exist / is not available (-32601).
    #[must_use]
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("Method not found: {method}"),
            data: None,
        }
    }

    /// Standard error: Invalid method parameter(s) (-32602).
    #[must_use]
    pub fn invalid_params(msg: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: msg.into(),
            data: None,
        }
    }

    /// Standard error: Internal JSON-RPC error (-32603).
    #[must_use]
    pub fn internal_error(msg: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: msg.into(),
            data: None,
        }
    }
}

/// Outgoing JSON-RPC 2.0 Response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    /// JSON-RPC version string (always "2.0").
    pub jsonrpc: String,
    /// The request ID being acknowledged.
    pub id: Option<RequestId>,
    /// Successful result payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Error payload in case of failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    /// Creates a successful response for the given request ID.
    #[must_use]
    pub fn success(id: Option<RequestId>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    /// Creates an error response for the given request ID.
    #[must_use]
    pub fn error(id: Option<RequestId>, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// Server information provided during the MCP `initialize` handshake.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Name of the MCP server daemon.
    pub name: String,
    /// Version string of the server daemon.
    pub version: String,
}

/// Server capabilities declared during initialization.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerCapabilities {
    /// Tool provider capability settings.
    pub tools: Option<ToolsCapability>,
}

/// Declares support for MCP tools.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolsCapability {
    /// Whether the server emits tool list changes.
    #[serde(default)]
    pub list_changed: bool,
}

/// Response payload for the `initialize` method.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitializeResult {
    /// Supported MCP protocol version.
    #[serde(rename = "protocolVersion")]
    pub protocol_version: String,
    /// Capabilities supported by this server.
    pub capabilities: ServerCapabilities,
    /// Server identity metadata.
    #[serde(rename = "serverInfo")]
    pub server_info: ServerInfo,
}

/// Definition of an MCP tool exposed by the daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    /// Unique name of the tool.
    pub name: String,
    /// Descriptive summary of what the tool accomplishes.
    pub description: String,
    /// JSON schema describing the required and optional input arguments.
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

/// Text content block in a tool response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentBlock {
    /// Type discriminator (typically "text").
    #[serde(rename = "type")]
    pub kind: String,
    /// Textual payload.
    pub text: String,
}

/// Result returned from executing an MCP tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallToolResult {
    /// Array of content blocks returned by the tool.
    pub content: Vec<ContentBlock>,
    /// Flag indicating whether the tool execution resulted in an error state.
    #[serde(rename = "isError")]
    pub is_error: bool,
}

impl CallToolResult {
    /// Creates a successful tool result containing formatted text or JSON string.
    #[must_use]
    pub fn success(text: impl Into<String>) -> Self {
        Self {
            content: vec![ContentBlock {
                kind: "text".to_string(),
                text: text.into(),
            }],
            is_error: false,
        }
    }

    /// Creates an error tool result containing the failure explanation.
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![ContentBlock {
                kind: "text".to_string(),
                text: message.into(),
            }],
            is_error: true,
        }
    }
}
