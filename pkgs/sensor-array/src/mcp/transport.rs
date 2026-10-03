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

/// Runs the MCP server loop over standard input and output.
pub async fn run_stdio(server: Arc<McpServer>, cancel: CancellationToken) -> Result<()> {
    info!("Starting MCP stdio transport loop");

    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                info!("Shutdown signal received, closing stdio transport");
                break;
            }
            line_res = reader.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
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
                            if let Err(e) = stdout.write_all(serialized.as_bytes()).await {
                                return Err(SensorError::Io(format!("Failed to write to stdout: {e}")));
                            }
                            if let Err(e) = stdout.flush().await {
                                return Err(SensorError::Io(format!("Failed to flush stdout: {e}")));
                            }
                        }
                    }
                    Ok(None) => {
                        debug!("EOF received on stdin, terminating stdio session");
                        break;
                    }
                    Err(e) => {
                        error!("Error reading line from stdin: {e}");
                        return Err(SensorError::Io(e.to_string()));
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
                return Err(SensorError::Io(format!(
                    "Path '{}' exists and is not a Unix domain socket; refusing to overwrite",
                    socket_path.display()
                )));
            }
        }
    }

    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            SensorError::Io(format!(
                "Failed to create socket directory {}: {e}",
                parent.display()
            ))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    let listener = UnixListener::bind(&socket_path).map_err(|e| {
        SensorError::Io(format!(
            "Failed to bind Unix socket at {}: {e}",
            socket_path.display()
        ))
    })?;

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
    let mut reader = BufReader::new(reader_half).lines();

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                break;
            }
            line_res = reader.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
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
                    Ok(None) => break,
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
