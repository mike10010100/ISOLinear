//! MCP transport implementations for standard I/O and Unix domain sockets.

use crate::error::{Result, SensorError};
use crate::mcp::protocol::{JsonRpcError, JsonRpcMessage, JsonRpcResponse};
use crate::mcp::server::McpServer;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

/// Maximum allowed byte length for a single JSON-RPC line (`1 MiB`).
pub const MAX_MCP_LINE_BYTES: usize = 1024 * 1024;

/// Result of reading a bounded JSON-RPC line from an async buffered reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoundedLine {
    /// Complete UTF-8 line within the configured byte budget.
    Line(String),
    /// Line exceeded `max_bytes` and was drained up to the trailing newline/EOF.
    Oversized,
    /// Clean end-of-stream with zero pending bytes.
    Eof,
}

/// Reads a single newline-delimited UTF-8 line from `reader`, draining without
/// unbounded allocation if the line exceeds `max_bytes`.
pub async fn read_bounded_line<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max_bytes: usize,
) -> std::io::Result<BoundedLine> {
    let mut buf = Vec::new();
    let mut oversized = false;

    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() && !oversized {
                return Ok(BoundedLine::Eof);
            }
            break;
        }

        if let Some(newline_pos) = available.iter().position(|&b| b == b'\n') {
            let chunk = &available[..=newline_pos];
            if !oversized && buf.len() + chunk.len() <= max_bytes {
                buf.extend_from_slice(chunk);
            } else {
                oversized = true;
            }
            let consumed = newline_pos + 1;
            reader.consume(consumed);
            break;
        }

        let len = available.len();
        if !oversized && buf.len() + len <= max_bytes {
            buf.extend_from_slice(available);
        } else {
            oversized = true;
            buf.clear();
        }
        reader.consume(len);
    }

    if oversized {
        return Ok(BoundedLine::Oversized);
    }

    let s = String::from_utf8(buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(BoundedLine::Line(s))
}

/// Runs the MCP server loop over standard input and output.
pub async fn run_stdio(server: Arc<McpServer>, cancel: CancellationToken) -> Result<()> {
    info!("Starting MCP stdio transport loop");

    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin);
    let mut stdout = tokio::io::stdout();

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                info!("Shutdown signal received, closing stdio transport");
                break;
            }
            line_res = read_bounded_line(&mut reader, MAX_MCP_LINE_BYTES) => {
                match line_res {
                    Ok(BoundedLine::Line(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        let maybe_response = process_line(&server, trimmed).await;
                        if let Some(resp) = maybe_response {
                            let mut serialized = match serde_json::to_string(&resp) {
                                Ok(s) => s,
                                Err(e) => {
                                    error!("Failed to serialize JSON-RPC response: {e}");
                                    continue;
                                }
                            };
                            serialized.push('\n');
                            stdout.write_all(serialized.as_bytes()).await?;
                            stdout.flush().await?;
                        }
                    }
                    Ok(BoundedLine::Oversized) => {
                        let resp = JsonRpcResponse::error(
                            None,
                            JsonRpcError::invalid_request(format!(
                                "JSON-RPC request line exceeds maximum size of {MAX_MCP_LINE_BYTES} bytes"
                            )),
                        );
                        if let Ok(mut serialized) = serde_json::to_string(&resp) {
                            serialized.push('\n');
                            stdout.write_all(serialized.as_bytes()).await?;
                            stdout.flush().await?;
                        }
                    }
                    Ok(BoundedLine::Eof) => {
                        debug!("EOF received on stdin, terminating stdio session");
                        break;
                    }
                    Err(e) => {
                        error!("Error reading line from stdin: {e}");
                        return Err(SensorError::Io(e));
                    }
                }
            }
        }
    }

    Ok(())
}

/// Runs the MCP server listening on a Unix domain socket.
pub async fn run_socket(
    server: Arc<McpServer>,
    socket_path: PathBuf,
    cancel: CancellationToken,
) -> Result<()> {
    info!(
        "Binding MCP Unix domain socket at {}",
        socket_path.display()
    );

    // Clean up stale socket file if present (verifying it is indeed a socket)
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if let Ok(meta) = std::fs::symlink_metadata(&socket_path) {
            if meta.file_type().is_socket() {
                let _ = std::fs::remove_file(&socket_path);
            } else {
                return Err(SensorError::Io(std::io::Error::other(format!(
                    "Path '{}' exists and is not a Unix domain socket; refusing to overwrite",
                    socket_path.display()
                ))));
            }
        }
    }

    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    let listener = UnixListener::bind(&socket_path)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) =
            std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))
        {
            warn!(
                "Failed to set permissions 0600 on {}: {e}",
                socket_path.display()
            );
        }
    }

    let cleaner_path = socket_path.clone();
    let cleanup_guard = SocketCleanupGuard(cleaner_path);
    let conn_semaphore = Arc::new(tokio::sync::Semaphore::new(32));

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                info!("Shutdown signal received, closing Unix socket listener");
                break;
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, _addr)) => {
                        let Ok(permit) = conn_semaphore.clone().try_acquire_owned() else {
                            warn!("Maximum concurrent socket connections reached (32); rejecting client");
                            drop(stream);
                            continue;
                        };
                        let server_clone = Arc::clone(&server);
                        let client_cancel = cancel.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            if let Err(e) = handle_socket_client(server_clone, stream, client_cancel).await {
                                warn!("Error handling socket client: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        warn!("Unix socket accept error: {e}");
                    }
                }
            }
        }
    }

    drop(cleanup_guard);
    Ok(())
}

async fn handle_socket_client(
    server: Arc<McpServer>,
    stream: UnixStream,
    cancel: CancellationToken,
) -> Result<()> {
    let (reader_half, mut writer_half) = stream.into_split();
    let mut reader = BufReader::new(reader_half);

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                break;
            }
            line_res = read_bounded_line(&mut reader, MAX_MCP_LINE_BYTES) => {
                match line_res {
                    Ok(BoundedLine::Line(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        let maybe_response = process_line(&server, trimmed).await;
                        if let Some(resp) = maybe_response {
                            let mut serialized = match serde_json::to_string(&resp) {
                                Ok(s) => s,
                                Err(e) => {
                                    error!("Failed to serialize socket response: {e}");
                                    continue;
                                }
                            };
                            serialized.push('\n');
                            if let Err(e) = writer_half.write_all(serialized.as_bytes()).await {
                                debug!("Socket client disconnected during write: {e}");
                                break;
                            }
                            if let Err(e) = writer_half.flush().await {
                                debug!("Socket client flush error: {e}");
                                break;
                            }
                        }
                    }
                    Ok(BoundedLine::Oversized) => {
                        let resp = JsonRpcResponse::error(
                            None,
                            JsonRpcError::invalid_request(format!(
                                "JSON-RPC request line exceeds maximum size of {MAX_MCP_LINE_BYTES} bytes"
                            )),
                        );
                        if let Ok(mut serialized) = serde_json::to_string(&resp) {
                            serialized.push('\n');
                            let _ = writer_half.write_all(serialized.as_bytes()).await;
                            let _ = writer_half.flush().await;
                        }
                    }
                    Ok(BoundedLine::Eof) => break,
                    Err(e) => {
                        debug!("Socket read error: {e}");
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}

async fn process_line(server: &McpServer, raw_line: &str) -> Option<JsonRpcResponse> {
    match serde_json::from_str::<JsonRpcMessage>(raw_line) {
        Ok(msg) => server.handle_message(msg).await,
        Err(e) => Some(JsonRpcResponse::error(
            None,
            JsonRpcError::parse_error(format!("Malformed JSON-RPC request: {e}")),
        )),
    }
}

struct SocketCleanupGuard(PathBuf);

impl Drop for SocketCleanupGuard {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}
