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

        /// Optional LLM API endpoint URL (e.g. http://127.0.0.1:11434).
        #[arg(long)]
        api_url: Option<String>,

        /// Optional LLM model name (e.g. qwen2.5-coder:latest, llama3.2).
        #[arg(long)]
        model: Option<String>,

        /// Force heuristic planner without querying LLM.
        #[arg(long)]
        heuristic_only: bool,
    },
    /// Checks connectivity to the LLM backend (Ollama / OpenAI).
    LlmStatus,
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

use std::io::Write;

fn safe_println(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{s}");
    let _ = stdout.flush();
}

fn safe_eprintln(s: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{s}");
    let _ = stderr.flush();
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let mcp = McpClient::new();

    match cli.command {
        Commands::Run {
            prompt,
            api_url,
            model,
            heuristic_only,
        } => {
            let llm = if heuristic_only {
                None
            } else {
                let mut config = agent_bridge::LlmConfig::default();
                if let Some(url) = api_url {
                    config.endpoint = url;
                }
                if let Some(m) = model {
                    config.model = m;
                }
                Some(agent_bridge::LlmClient::new(config))
            };
            let orchestrator = AgentOrchestrator::with_llm(mcp, llm);
            if let Err(e) = orchestrator.execute(&prompt).await {
                emit_event(&AgentEvent::Error {
                    message: e.to_string(),
                });
                emit_event(&AgentEvent::Done);
            }
        }
        Commands::LlmStatus => {
            let config = agent_bridge::LlmConfig::default();
            let client = agent_bridge::LlmClient::new(config.clone());
            if client.is_available().await {
                safe_println(&format!(
                    "ONLINE: LLM endpoint {} (model: {}, provider: {:?})",
                    config.endpoint, config.model, config.provider
                ));
            } else {
                safe_println(&format!(
                    "OFFLINE: LLM endpoint {} not responding (fallback to heuristic planner active)",
                    config.endpoint
                ));
            }
        }
        Commands::Telemetry => match query_hud_telemetry(&mcp).await {
            Ok(telemetry) => {
                let json = serde_json::to_string(&telemetry)?;
                safe_println(&json);
            }
            Err(e) => {
                safe_eprintln(&format!("Failed to query telemetry: {e}"));
            }
        },
        Commands::Tools => match mcp.list_tools().await {
            Ok(tools) => {
                let json = serde_json::to_string_pretty(&tools)?;
                safe_println(&json);
            }
            Err(e) => {
                safe_eprintln(&format!("Failed to list tools: {e}"));
            }
        },
        Commands::Ping => {
            if mcp.is_available() {
                safe_println("PONG: sensor-array socket detected");
            } else {
                safe_eprintln("FAIL: sensor-array socket not found");
                std::process::exit(1);
            }
        }
        Commands::Voice { duration } => {
            let config = agent_bridge::VoiceConfig {
                max_record_seconds: duration,
                ..Default::default()
            };
            if let Err(e) = agent_bridge::trigger_voice_command(&config).await {
                safe_eprintln(&format!("Voice command failed: {e}"));
            }
        }
    }

    Ok(())
}
