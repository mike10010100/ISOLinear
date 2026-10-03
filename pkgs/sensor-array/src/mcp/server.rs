//! MCP Server engine handling JSON-RPC dispatching and protocol lifecycle.

use crate::mcp::protocol::{
    CallToolResult, InitializeResult, JsonRpcError, JsonRpcMessage, JsonRpcResponse,
    ServerCapabilities, ServerInfo, ToolsCapability,
};
use crate::tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::Arc;

/// Core MCP server coordinating protocol messages with system tool executions.
#[derive(Debug, Clone)]
pub struct McpServer {
    registry: Arc<ToolRegistry>,
    version: &'static str,
}

impl McpServer {
    /// Creates a new `McpServer` instance with the given tool registry.
    #[must_use]
    pub const fn new(registry: Arc<ToolRegistry>) -> Self {
        Self {
            registry,
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    /// Processes a single incoming JSON-RPC message and produces an optional response.
    pub async fn handle_message(&self, message: JsonRpcMessage) -> Option<JsonRpcResponse> {
        let id = message.id.clone();

        match message.method.as_str() {
            "initialize" => {
                let req_id = id?;
                let init_res = InitializeResult {
                    protocol_version: "2024-11-05".to_string(),
                    capabilities: ServerCapabilities {
                        tools: Some(ToolsCapability {
                            list_changed: false,
                        }),
                    },
                    server_info: ServerInfo {
                        name: "sensor-array".to_string(),
                        version: self.version.to_string(),
                    },
                };
                match serde_json::to_value(init_res) {
                    Ok(val) => Some(JsonRpcResponse::success(Some(req_id), val)),
                    Err(e) => Some(JsonRpcResponse::error(
                        Some(req_id),
                        JsonRpcError::internal_error(e.to_string()),
                    )),
                }
            }
            "notifications/initialized" => {
                // MCP client notification acknowledging initialization; no response returned
                None
            }
            "ping" => {
                let req_id = id?;
                Some(JsonRpcResponse::success(Some(req_id), json!({})))
            }
            "tools/list" => {
                let req_id = id?;
                let tools = self.registry.list_tools();
                Some(JsonRpcResponse::success(
                    Some(req_id),
                    json!({ "tools": tools }),
                ))
            }
            "tools/call" => {
                let req_id = id?;
                let response = self.handle_tool_call(message.params).await;
                Some(match response {
                    Ok(call_result) => match serde_json::to_value(call_result) {
                        Ok(val) => JsonRpcResponse::success(Some(req_id), val),
                        Err(e) => JsonRpcResponse::error(
                            Some(req_id),
                            JsonRpcError::internal_error(e.to_string()),
                        ),
                    },
                    Err(rpc_err) => JsonRpcResponse::error(Some(req_id), rpc_err),
                })
            }
            unknown_method => {
                // If it is a notification (no id), we drop it silently; otherwise return error
                id.map(|req_id| {
                    JsonRpcResponse::error(
                        Some(req_id),
                        JsonRpcError::method_not_found(unknown_method),
                    )
                })
            }
        }
    }

    async fn handle_tool_call(
        &self,
        params: Option<Value>,
    ) -> std::result::Result<CallToolResult, JsonRpcError> {
        let params_val =
            params.ok_or_else(|| JsonRpcError::invalid_params("Missing params object"))?;

        let name = params_val
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| JsonRpcError::invalid_params("Missing or invalid 'name' in params"))?;

        let arguments = params_val
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        match self.registry.call_tool(name, arguments).await {
            Ok(result) => Ok(result),
            Err(e) => {
                // In MCP, domain tool failures are formatted as a CallToolResult with is_error = true
                Ok(CallToolResult::error(e.to_string()))
            }
        }
    }
}
