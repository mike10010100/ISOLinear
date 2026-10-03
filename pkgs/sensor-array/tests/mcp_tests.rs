//! Integration tests for MCP protocol framing, schema validation, and tool dispatching.

use sensor_array::mcp::protocol::{
    CallToolResult, JsonRpcError, JsonRpcMessage, JsonRpcResponse, RequestId,
};
use serde_json::json;

#[test]
fn test_json_rpc_request_serialization() {
    let req = JsonRpcMessage {
        jsonrpc: "2.0".to_string(),
        id: Some(RequestId::Number(42)),
        method: "tools/list".to_string(),
        params: None,
    };

    let serialized = serde_json::to_string(&req).expect("Failed to serialize request");
    assert!(serialized.contains("\"id\":42"));
    assert!(serialized.contains("\"method\":\"tools/list\""));

    let deserialized: JsonRpcMessage =
        serde_json::from_str(&serialized).expect("Failed to deserialize request");
    assert_eq!(deserialized.id, Some(RequestId::Number(42)));
    assert_eq!(deserialized.method, "tools/list");
}

#[test]
fn test_json_rpc_notification_serialization() {
    let notif = JsonRpcMessage {
        jsonrpc: "2.0".to_string(),
        id: None,
        method: "notifications/initialized".to_string(),
        params: None,
    };

    let serialized = serde_json::to_string(&notif).expect("Failed to serialize notification");
    assert!(!serialized.contains("\"id\""));
    assert!(serialized.contains("\"method\":\"notifications/initialized\""));
}

#[test]
fn test_json_rpc_response_success() {
    let resp = JsonRpcResponse::success(
        Some(RequestId::String("req-1".to_string())),
        json!({"ok": true}),
    );
    let serialized = serde_json::to_string(&resp).expect("Failed to serialize response");
    assert!(serialized.contains("\"result\":{\"ok\":true}"));
    assert!(!serialized.contains("\"error\""));
}

#[test]
fn test_json_rpc_response_error() {
    let err = JsonRpcError::method_not_found("unknown_method");
    let resp = JsonRpcResponse::error(Some(RequestId::Number(100)), err);
    let serialized = serde_json::to_string(&resp).expect("Failed to serialize error response");
    assert!(serialized.contains("\"code\":-32601"));
    assert!(serialized.contains("Method not found: unknown_method"));
}

#[test]
fn test_call_tool_result_format() {
    let success = CallToolResult::success("sensor telemetry snapshot");
    assert!(!success.is_error);
    assert_eq!(success.content.len(), 1);
    assert_eq!(success.content[0].kind, "text");
    assert_eq!(success.content[0].text, "sensor telemetry snapshot");

    let failure = CallToolResult::error("device offline");
    assert!(failure.is_error);
    assert_eq!(failure.content[0].text, "device offline");
}
