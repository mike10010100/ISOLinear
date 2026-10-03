//! `isolinear-agent`: CLI bridge for the Ambient HUD.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]

use agent_bridge::{
    planner::{emit_event, AgentEvent},
    query_hud_telemetry, AgentOrchestrator, McpClient, Result,
};
use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(name = "isolinear-agent")]
#[command(about = "ISOLinear Ambient HUD Agent Orchestrator & MCP Client")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Evaluates a prompt, invokes relevant MCP tools, and streams events.
    Run {
        /// The instruction or question from the user.
        #[arg(short, long)]
        prompt: String,
    },
    /// Queries real-time compact system telemetry for the HUD header.
    Telemetry,
    /// Lists all tools currently exposed by the sensor-array daemon.
    Tools,
    /// Checks connectivity to the sensor-array MCP socket.
    Ping,
    /// Triggers speech capture, transcription, and submission to the Ambient HUD.
    Voice {
        /// Optional maximum recording duration in seconds.
        #[arg(short, long, default_value_t = 5)]
        duration: u32,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let mcp = McpClient::new();

    match cli.command {
        Commands::Run { prompt } => {
            let orchestrator = AgentOrchestrator::new(mcp);
            if let Err(e) = orchestrator.execute(&prompt).await {
                emit_event(&AgentEvent::Error {
                    message: e.to_string(),
                });
                emit_event(&AgentEvent::Done);
            }
        }
        Commands::Telemetry => match query_hud_telemetry(&mcp).await {
            Ok(telemetry) => {
                let json = serde_json::to_string(&telemetry)?;
                println!("{json}");
            }
            Err(e) => {
                eprintln!("Failed to query telemetry: {e}");
            }
        },
        Commands::Tools => match mcp.list_tools().await {
            Ok(tools) => {
                let json = serde_json::to_string_pretty(&tools)?;
                println!("{json}");
            }
            Err(e) => {
                eprintln!("Failed to list tools: {e}");
            }
        },
        Commands::Ping => {
            if mcp.is_available() {
                println!("PONG: sensor-array socket detected");
            } else {
                eprintln!("FAIL: sensor-array socket not found");
                std::process::exit(1);
            }
        }
        Commands::Voice { duration } => {
            let config = agent_bridge::VoiceConfig {
                max_record_seconds: duration,
                ..Default::default()
            };
            if let Err(e) = agent_bridge::trigger_voice_command(&config).await {
                eprintln!("Voice command failed: {e}");
            }
        }
    }

    Ok(())
}
