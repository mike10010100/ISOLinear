#![deny(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    missing_docs,
    rust_2018_idioms
)]
#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc)]

//! Entry point for the `sensor-array` daemon binary.

use clap::Parser;
use sensor_array::error::Result;
use sensor_array::mcp::{run_socket, run_stdio, McpServer};
use sensor_array::tools::ToolRegistry;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

/// Command line arguments for `sensor-array`.
#[derive(Parser, Debug)]
#[command(
    name = "sensor-array",
    about = "Agent-native MCP Telemetry & Control Daemon for ISOLinear",
    version
)]
pub struct CliArgs {
    /// Run MCP server over standard input and output (default).
    #[arg(long, conflicts_with = "socket")]
    pub stdio: bool,

    /// Bind to a Unix domain socket at the specified path instead of stdio.
    #[arg(long, value_name = "SOCKET_PATH", conflicts_with = "stdio")]
    pub socket: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Direct all logging to stderr to protect stdout for MCP JSON-RPC protocol
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = CliArgs::parse();
    info!("Initializing ISOLinear Sensor Array daemon");

    let registry = Arc::new(ToolRegistry::new().await?);
    let server = Arc::new(McpServer::new(Arc::clone(&registry)));
    let cancel = CancellationToken::new();

    let cancel_sig = cancel.clone();
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut sigterm = signal(SignalKind::terminate()).ok();

            tokio::select! {
                res = tokio::signal::ctrl_c() => {
                    match res {
                        Ok(()) => info!("SIGINT / Ctrl-C received, initiating graceful shutdown"),
                        Err(e) => error!("Failed to listen for Ctrl-C: {e}"),
                    }
                }
                () = async {
                    if let Some(s) = sigterm.as_mut() {
                        s.recv().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {
                    info!("SIGTERM received, initiating graceful shutdown");
                }
            }
        }
        #[cfg(not(unix))]
        {
            if let Err(e) = tokio::signal::ctrl_c().await {
                error!("Failed to register Ctrl-C handler: {e}");
            } else {
                info!("SIGINT / Ctrl-C received, initiating graceful shutdown");
            }
        }
        cancel_sig.cancel();
    });

    if let Some(socket_path) = args.socket {
        let _watcher =
            sensor_array::spawn_systemd_failure_watcher(Arc::clone(&registry), cancel.clone());
        let _orders_scheduler =
            sensor_array::spawn_standing_orders_scheduler(Arc::clone(&registry), cancel.clone());
        run_socket(server, socket_path, cancel).await?;
    } else {
        run_stdio(server, cancel).await?;
    }

    info!("Sensor Array daemon shutdown complete");
    Ok(())
}
