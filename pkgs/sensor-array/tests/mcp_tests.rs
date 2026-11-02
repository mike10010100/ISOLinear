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

#[tokio::test]
async fn test_socket_transport_rejects_oversized_single_line_request_without_oom(
) -> Result<(), Box<dyn std::error::Error>> {
    use sensor_array::mcp::transport::{read_bounded_line, BoundedLine, MAX_MCP_LINE_BYTES};
    use sensor_array::{run_socket, McpServer, TimelineStore, ToolRegistry};
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;
    use tokio_util::sync::CancellationToken;

    // 1. Always verify `read_bounded_line` directly (works even in D-Bus-less Nix build sandboxes)
    let mut raw_stream = vec![b'x'; MAX_MCP_LINE_BYTES + 256];
    raw_stream.push(b'\n');
    raw_stream.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n");
    let mut mem_reader = BufReader::new(std::io::Cursor::new(raw_stream));

    let first = read_bounded_line(&mut mem_reader, MAX_MCP_LINE_BYTES).await?;
    assert_eq!(first, BoundedLine::Oversized);

    let second = read_bounded_line(&mut mem_reader, MAX_MCP_LINE_BYTES).await?;
    assert_eq!(
        second,
        BoundedLine::Line("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n".to_string())
    );

    let third = read_bounded_line(&mut mem_reader, MAX_MCP_LINE_BYTES).await?;
    assert_eq!(third, BoundedLine::Eof);

    // 2. When system D-Bus is available, also verify end-to-end over `run_socket`
    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let Ok(base_registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let registry = Arc::new(base_registry.with_timeline(timeline));
    let tmp = tempfile::tempdir()?;
    let sock_path = tmp.path().join("mcp-test.sock");
    let server = Arc::new(McpServer::new(registry));
    let cancel = CancellationToken::new();

    let server_cancel = cancel.clone();
    let server_sock = sock_path.clone();
    let server_handle = tokio::spawn(async move {
        let _ = run_socket(server, server_sock, server_cancel).await;
    });

    for _ in 0..40 {
        if sock_path.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let stream = UnixStream::connect(&sock_path).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut oversized = vec![b'a'; MAX_MCP_LINE_BYTES + 128];
    oversized.push(b'\n');
    write_half.write_all(&oversized).await?;
    write_half.flush().await?;

    let mut resp_line = String::new();
    reader.read_line(&mut resp_line).await?;
    assert!(
        resp_line.contains("exceeds maximum size"),
        "Expected oversized line rejection error, got: {resp_line}"
    );

    write_half
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n")
        .await?;
    write_half.flush().await?;

    let mut ping_resp = String::new();
    reader.read_line(&mut ping_resp).await?;
    assert!(
        ping_resp.contains("\"id\":7"),
        "Expected valid ping response after oversized line, got: {ping_resp}"
    );

    cancel.cancel();
    let _ = server_handle.await;
    Ok(())
}
