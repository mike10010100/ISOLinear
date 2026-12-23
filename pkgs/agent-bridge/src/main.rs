//! `isolinear-agent`: CLI bridge for the Ambient HUD.

#![forbid(unsafe_code)]
#![deny(clippy::all)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::missing_errors_doc)]

use agent_bridge::{
    execute_approved_proposal, listen_hands_free,
    planner::{emit_event, AgentEvent},
    query_hud_telemetry, speak_response, stop_active_tts, stop_active_voice_recording,
    stop_hands_free_listener, undo_last_proposal, AgentOrchestrator, McpClient, ProposalStore,
    Result, SessionStore, TtsConfig, VadConfig,
};
use clap::{Parser, Subcommand};
use std::io::Write;

#[derive(Parser, Debug)]
#[command(name = "isolinear-agent", author, version)]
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

        /// Optional LLM API endpoint URL (e.g. `<http://127.0.0.1:11434>`).
        #[arg(long)]
        api_url: Option<String>,

        /// Optional LLM model name (e.g. `qwen2.5-coder:latest`, `llama3.2`).
        #[arg(long)]
        model: Option<String>,

        /// Force heuristic planner without querying LLM.
        #[arg(long)]
        heuristic_only: bool,
    },
    /// Checks connectivity to the LLM backend (Ollama / `OpenAI` / Anthropic / Gemini).
    LlmStatus {
        /// Emit structured JSON summary (used by Quickshell Ambient HUD).
        #[arg(long)]
        json: bool,
    },
    /// Inspect, probe available models, or switch the persisted LLM provider/endpoint/model live.
    Llm {
        /// Provider protocol (`ollama`, `openai`, `anthropic`, `gemini`).
        #[arg(long)]
        provider: Option<String>,

        /// HTTP(S) base endpoint URL (e.g. `http://192.168.1.50:11434`).
        #[arg(long)]
        endpoint: Option<String>,

        /// Model identifier (e.g. `gemma4:26b`, `gpt-4o-mini`, `claude-sonnet-4-20250514`).
        #[arg(long)]
        model: Option<String>,

        /// Optional API key stored strictly in `0600` `~/.config/isolinear/llm.secret` (never written to `llm.json`).
        #[arg(long)]
        api_key: Option<String>,

        /// HTTP streaming timeout in seconds (`15..=900`).
        #[arg(long)]
        timeout_secs: Option<u64>,

        /// Optional Ollama `num_ctx` context window size (`4096..=131072`).
        #[arg(long)]
        num_ctx: Option<u64>,

        /// Probe and list available models without saving configuration changes.
        #[arg(long)]
        models: bool,

        /// Remove `~/.config/isolinear/llm.json` and revert to environment defaults.
        #[arg(long)]
        reset: bool,

        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Queries real-time compact system telemetry for the HUD header.
    Telemetry,
    /// Lists, evaluates, pauses, resumes, or deletes durable Standing Orders via `sensor-array`.
    Orders {
        /// List all configured Standing Orders (default when no action flag is supplied).
        #[arg(long)]
        list: bool,

        /// Immediately evaluate a Standing Order by slug identifier.
        #[arg(long)]
        run: Option<String>,

        /// Enable (resume) a paused Standing Order by slug identifier.
        #[arg(long)]
        enable: Option<String>,

        /// Disable (pause) an active Standing Order by slug identifier.
        #[arg(long)]
        disable: Option<String>,

        /// Delete a Standing Order permanently by slug identifier.
        #[arg(long)]
        delete: Option<String>,

        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Lists all tools currently exposed by the sensor-array daemon.
    Tools,
    /// Checks connectivity to the sensor-array MCP socket.
    Ping,
    /// Triggers push-to-talk or hands-free VAD voice capture, transcription, and HUD dispatch.
    Voice {
        /// Optional maximum recording duration in seconds (defaults to `ISOLINEAR_VOICE_DURATION_SECS` or 15).
        #[arg(short, long)]
        duration: Option<u32>,

        /// Path to whisper GGML model weights file.
        #[arg(short, long)]
        model: Option<std::path::PathBuf>,

        /// Start (or toggle off) continuous hands-free energy-based VAD voice listening.
        #[arg(long)]
        listen: bool,

        /// Optional wake-word prefix required in hands-free mode (e.g. `computer`; pass `""` to disable gating).
        #[arg(long)]
        wake_word: Option<String>,

        /// Normalized PCM RMS threshold (`0.0..1.0`) for VAD speech onset detection (default: 0.025).
        #[arg(long, default_value_t = 0.025)]
        threshold: f32,

        /// Optional cap on utterances before hands-free mode exits (useful for testing).
        #[arg(long)]
        max_utterances: Option<usize>,

        /// Explicitly stop active voice recording, hands-free VAD listener, and active TTS playback.
        #[arg(long)]
        stop: bool,
    },
    /// Speaks a concise Ship's Computer response via offline neural/local TTS (`piper-tts` / `espeak-ng`).
    Speak {
        /// Response prose or markdown to sanitize and synthesize aloud.
        #[arg(short, long)]
        text: Option<String>,

        /// Optional path to a `piper` `.onnx` neural voice model.
        #[arg(short, long)]
        model: Option<std::path::PathBuf>,

        /// Speech rate in WPM for `espeak-ng` fallback (default: 175).
        #[arg(short, long, default_value_t = 175)]
        rate: u32,

        /// Synthesize WAV without invoking PipeWire/ALSA playback.
        #[arg(long)]
        no_play: bool,

        /// Optional path to save the synthesized WAV file.
        #[arg(long)]
        output_wav: Option<std::path::PathBuf>,

        /// Immediately interrupt any active TTS playback.
        #[arg(long)]
        stop: bool,

        /// Emit structured JSON summary of the synthesis outcome.
        #[arg(long)]
        json: bool,
    },
    /// Queries the Universal Memory audit trail and event log.
    Timeline {
        /// Number of seconds in the past to query (e.g. 1200 for last 20 minutes).
        #[arg(short, long)]
        since: Option<u64>,

        /// Only show failure and error events.
        #[arg(short, long)]
        only_errors: bool,

        /// Search text within event action, tags, or details.
        #[arg(long)]
        search: Option<String>,

        /// Maximum number of events to display.
        #[arg(short, long, default_value_t = 20)]
        limit: u32,
    },
    /// Applies an interactive action card confirmed by the operator in the HUD.
    Apply {
        /// The action identifier (e.g. "`apply_system_change`", "`apply_git_patch`", "engage", "undo").
        #[arg(short, long)]
        action: String,

        /// Optional target specification or file path.
        #[arg(short, long)]
        target: Option<String>,
    },
    /// Records a failed interactive terminal command into Universal Memory (used by shell hook).
    RecordShellFailure {
        /// The shell command that failed.
        #[arg(short, long)]
        command: String,

        /// Non-zero exit code returned by the command.
        #[arg(short, long)]
        exit_code: i32,

        /// Working directory where the command was executed.
        #[arg(long)]
        cwd: Option<String>,

        /// Optional command execution duration in milliseconds.
        #[arg(long)]
        duration_ms: Option<u64>,

        /// Optional captured terminal output / stderr excerpt from Kitty scrollback (bounded to 4 KiB).
        #[arg(long)]
        stderr_excerpt: Option<String>,

        /// Suppress errors if the ambient daemon is offline.
        #[arg(short, long)]
        quiet: bool,
    },
    /// Inspects or resets the stateful multi-turn conversational session.
    Session {
        /// Clear the active session state and conversation history.
        #[arg(long)]
        clear: bool,
    },
    /// Runs autonomous "Yellow Alert" self-diagnosis and stages a remediation card if a unit failed.
    Triage,
    /// Atomically reverses the most recently applied proposal from the Time-Travel Execution Ledger.
    Undo {
        /// Optional specific ledger entry ID or proposal ID to revert.
        #[arg(short, long)]
        id: Option<String>,

        /// List all recorded execution ledger entries instead of reverting.
        #[arg(short, long)]
        list: bool,
    },
    /// Directly dispatches a Hyprland compositor command via `sensor-array` MCP without LLM routing.
    Dispatch {
        /// Dispatch command (e.g. `workspace 2`, `close`, `fullscreen`, `float`).
        #[arg(short, long)]
        command: String,
    },
    /// Queries the live visual theme and Dynamic QML Canvas state for Quickshell hot-reload.
    Theme,
    /// Reads active on-screen LCARS annotations JSON for Quickshell's click-through overlay.
    Annotations,
    /// Engages the emergency GUI automation kill-switch immediately and clears active annotations.
    InputAbort {
        /// Optional reason recorded in the abort sentinel.
        #[arg(short, long, default_value = "Operator hotkey kill-switch")]
        reason: String,
    },
    /// Dismisses the active Dynamic QML Canvas overlay via `sensor-array`.
    CanvasDismiss,
    /// Dispatches an allowlisted interactive Barkley HMI action from a Dynamic QML Canvas panel.
    CanvasAct {
        /// Allowlisted MCP tool name (e.g. `audio_set_volume`, `theme_set`, `display_set_brightness`).
        #[arg(short, long)]
        tool: String,

        /// JSON object arguments for the allowlisted tool.
        #[arg(short, long, default_value = "{}")]
        args: String,
    },
    /// Smart Intent Opener: detect MIME type, isolate untrusted downloads, or launch on-demand Nix capability.
    Open {
        /// Target file path or `file://` URI.
        target: String,

        /// Return the resolved capability plan without launching any handler or sandbox.
        #[arg(long)]
        dry_run: bool,

        /// Force Holodeck Bubblewrap isolation even for trusted directories.
        #[arg(long)]
        sandbox: bool,

        /// Explicitly trust an untrusted download path to launch outside Holodeck.
        #[arg(long, conflicts_with = "sandbox")]
        trust: bool,

        /// Stage a reversible NixOS promotion proposal to install the resolved package permanently.
        #[arg(long)]
        promote: bool,

        /// Materialize a live interactive Data Inspector QML panel on the Wayland Dynamic Canvas.
        #[arg(long)]
        canvas: bool,

        /// Pin the generated Data Inspector panel alongside existing pinned panels (used with `--canvas`).
        #[arg(long)]
        pin: bool,

        /// Output structured JSON instead of markdown.
        #[arg(long)]
        json: bool,
    },
    /// Displays live ambient OS context (recent Downloads + recent Universal Memory failures).
    Context,
    /// Searches, syncs, installs, verifies, or removes Isolinear Chips for the HUD Gallery & CLI.
    Chips {
        /// Optional keyword search query.
        #[arg(long)]
        query: Option<String>,

        /// Optional kind filter (`qml_panel`, `screensaver`, `theme`, `adaptive_module`, `mcp_tool`, `bundle`).
        #[arg(long)]
        kind: Option<String>,

        /// Fetch the live community `chips/index.json` registry (with cached offline fallback).
        #[arg(long)]
        remote: bool,

        /// Install (and activate if QML/screensaver/theme) a chip by id, path, or `github:owner/repo#id`.
        #[arg(long)]
        install: Option<String>,

        /// Run the deterministic Bubblewrap Holodeck verifier on an installed `mcp_tool` chip.
        #[arg(long)]
        verify: Option<String>,

        /// Remove an installed Isolinear Chip by slug identifier.
        #[arg(long)]
        remove: Option<String>,

        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
}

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
#[allow(clippy::too_many_lines)]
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
        Commands::LlmStatus { json } => {
            handle_llm_status_command(json).await?;
        }
        Commands::Llm {
            provider,
            endpoint,
            model,
            api_key,
            timeout_secs,
            num_ctx,
            models,
            reset,
            json,
        } => {
            handle_llm_command(
                provider.as_deref(),
                endpoint.as_deref(),
                model.as_deref(),
                api_key.as_deref(),
                timeout_secs,
                num_ctx,
                models,
                reset,
                json,
            )
            .await?;
        }
        Commands::Telemetry => match query_hud_telemetry(&mcp).await {
            Ok(telemetry) => {
                let json = serde_json::to_string(&telemetry)?;
                safe_println(&json);
            }
            Err(e) => {
                safe_eprintln(&format!("Failed to query telemetry: {e}"));
                std::process::exit(1);
            }
        },
        Commands::Tools => match mcp.list_tools().await {
            Ok(tools) => {
                let json = serde_json::to_string_pretty(&tools)?;
                safe_println(&json);
            }
            Err(e) => {
                safe_eprintln(&format!("Failed to list tools: {e}"));
                std::process::exit(1);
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
        Commands::Voice {
            duration,
            model,
            listen,
            wake_word,
            threshold,
            max_utterances,
            stop,
        } => {
            if stop {
                let stopped_rec = stop_active_voice_recording().await;
                let stopped_vad = stop_hands_free_listener().await;
                let stopped_tts = stop_active_tts().await;
                if stopped_rec || stopped_vad || stopped_tts {
                    safe_println(&format!(
                        "STOPPED: recording={stopped_rec} hands_free={stopped_vad} tts={stopped_tts}"
                    ));
                } else {
                    safe_println("IDLE: no active voice recording, VAD listener, or TTS playback");
                }
                return Ok(());
            }
            let mut config = agent_bridge::VoiceConfig {
                model_path: model,
                ..Default::default()
            };
            if let Some(d) = duration {
                config.max_record_seconds = d;
            }
            if listen {
                let effective_wake = match wake_word {
                    Some(w) if w.trim().is_empty() => None,
                    Some(w) => Some(w),
                    None => Some(config.wake_word.clone()),
                };
                let vad = VadConfig {
                    speech_threshold: threshold.clamp(0.001, 0.9),
                    wake_word: effective_wake,
                    max_utterances,
                    ..Default::default()
                };
                if let Err(e) = listen_hands_free(&config, &vad).await {
                    safe_eprintln(&format!("Hands-free VAD listener failed: {e}"));
                    std::process::exit(1);
                }
            } else if let Err(e) = agent_bridge::trigger_voice_command(&config).await {
                safe_eprintln(&format!("Voice command failed: {e}"));
                std::process::exit(1);
            }
        }
        Commands::Speak {
            text,
            model,
            rate,
            no_play,
            output_wav,
            stop,
            json: as_json,
        } => {
            if stop {
                let stopped = stop_active_tts().await;
                if as_json {
                    safe_println(&serde_json::json!({ "stopped": stopped }).to_string());
                } else if stopped {
                    safe_println("STOPPED: interrupted active TTS playback");
                } else {
                    safe_println("IDLE: no active TTS playback");
                }
                return Ok(());
            }
            let Some(prose) = text else {
                safe_eprintln("Provide --text <prose> or --stop");
                std::process::exit(1);
            };
            let cfg = TtsConfig {
                voice_model: model,
                rate_wpm: rate,
                play_audio: !no_play,
                output_wav,
            };
            match speak_response(&prose, &cfg).await {
                Ok(outcome) => {
                    if as_json {
                        safe_println(&serde_json::to_string_pretty(&outcome)?);
                    } else {
                        safe_println(&format!(
                            "SPOKEN [{}]: {} bytes ({} ms, played={}, interrupted={})",
                            outcome.engine,
                            outcome.wav_bytes,
                            outcome.duration_ms,
                            outcome.played,
                            outcome.interrupted
                        ));
                    }
                }
                Err(e) => {
                    if as_json {
                        safe_println(
                            &serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
                        );
                    } else {
                        safe_eprintln(&format!("Speech synthesis failed: {e}"));
                    }
                    std::process::exit(1);
                }
            }
        }
        Commands::Timeline {
            since,
            only_errors,
            search,
            limit,
        } => {
            let mut args = serde_json::json!({
                "limit": limit,
                "only_errors": only_errors,
            });
            if let Some(s) = since {
                args["since_seconds_ago"] = serde_json::json!(s);
            }
            if let Some(ref q) = search {
                args["search"] = serde_json::json!(q);
            }

            match mcp.call_tool("timeline_query", args).await {
                Ok(output) => {
                    let events: Vec<serde_json::Value> = output
                        .as_array()
                        .cloned()
                        .or_else(|| output.as_str().and_then(|s| serde_json::from_str(s).ok()))
                        .unwrap_or_default();

                    if events.is_empty() {
                        safe_println("No matching timeline events found.");
                    } else {
                        safe_println(&format!(
                            "{:<20} {:<10} {:<24} {:<10} {:<12}",
                            "TIMESTAMP", "STATUS", "ACTION", "DURATION", "SUBSYSTEM"
                        ));
                        safe_println(&"-".repeat(80));

                        for ev in events {
                            let ts = ev
                                .get("iso_timestamp")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("-");
                            let status = ev
                                .get("status")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("info");
                            let action = ev
                                .get("action")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("unknown");
                            let dur = ev
                                .get("duration_ms")
                                .and_then(serde_json::Value::as_u64)
                                .map_or_else(|| "-".to_string(), |d| format!("{d}ms"));
                            let source = ev
                                .get("source")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("-");

                            safe_println(&format!(
                                "{ts:<20} {status:<10} {action:<24} {dur:<10} {source:<12}"
                            ));

                            if let Some(details) = ev.get("details") {
                                if let Some(cmd) =
                                    details.get("command").and_then(serde_json::Value::as_str)
                                {
                                    let code = details
                                        .get("exit_code")
                                        .and_then(serde_json::Value::as_i64)
                                        .unwrap_or(1);
                                    safe_println(&format!("  └─ COMMAND: {cmd} (exit {code})"));
                                }
                                if let Some(err) =
                                    details.get("error").and_then(serde_json::Value::as_str)
                                {
                                    safe_println(&format!("  └─ ERROR: {err}"));
                                } else if let Some(out) =
                                    details.get("output").and_then(serde_json::Value::as_str)
                                {
                                    if status == "error" {
                                        let first = out.lines().next().unwrap_or(out).trim();
                                        if !first.is_empty() {
                                            safe_println(&format!("  └─ DIAGNOSTIC: {first}"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    safe_eprintln(&format!("Failed to query timeline: {e}"));
                    std::process::exit(1);
                }
            }
        }
        Commands::Apply { action, target } => {
            handle_apply_action(&mcp, &action, target.as_deref()).await?;
        }
        Commands::RecordShellFailure {
            command,
            exit_code,
            cwd,
            duration_ms,
            stderr_excerpt,
            quiet,
        } => {
            let trimmed_cmd = command.trim();
            if trimmed_cmd.is_empty() || exit_code == 0 || exit_code == 130 {
                return Ok(());
            }
            let first_bin = trimmed_cmd
                .split_whitespace()
                .next()
                .unwrap_or("shell")
                .rsplit('/')
                .next()
                .unwrap_or("shell");
            let working_dir = cwd.unwrap_or_else(|| {
                std::env::current_dir()
                    .map_or_else(|_| ".".to_string(), |p| p.to_string_lossy().to_string())
            });

            let mut details = serde_json::json!({
                "command": trimmed_cmd,
                "exit_code": exit_code,
                "cwd": working_dir,
                "error": format!("Command `{trimmed_cmd}` failed with exit code {exit_code} in `{working_dir}`"),
            });
            if let Some(ref raw_err) = stderr_excerpt {
                let trimmed = raw_err.trim();
                if !trimmed.is_empty() {
                    let bounded: String = trimmed.chars().take(4096).collect();
                    details["stderr"] = serde_json::json!(bounded);
                }
            }

            let mut payload = serde_json::json!({
                "event_type": "shell_command",
                "source": "bash-hook",
                "action": format!("shell_command_failed:{first_bin}"),
                "status": "error",
                "details": details,
                "tags": ["shell", "build", "failure", "terminal", first_bin],
            });
            if let Some(dur) = duration_ms {
                payload["duration_ms"] = serde_json::json!(dur);
            }

            match mcp.call_tool("timeline_record_event", payload).await {
                Ok(_) => {
                    if !quiet {
                        safe_println(&format!(
                            "Recorded shell failure for `{trimmed_cmd}` (exit {exit_code})"
                        ));
                    }
                }
                Err(e) => {
                    if !quiet {
                        safe_eprintln(&format!("Failed to record shell failure: {e}"));
                        std::process::exit(1);
                    }
                }
            }
        }
        Commands::Session { clear } => {
            let store = SessionStore::new();
            if clear {
                store.clear()?;
                safe_println("Session state cleared.");
            } else {
                let state = store.load();
                let json = serde_json::to_string_pretty(&state)?;
                safe_println(&json);
            }
        }
        Commands::Triage => {
            let orchestrator = AgentOrchestrator::with_llm(mcp, None);
            if let Err(e) = orchestrator
                .handle_yellow_alert_triage("Computer, status report")
                .await
            {
                emit_event(&AgentEvent::Error {
                    message: e.to_string(),
                });
            }
            emit_event(&AgentEvent::Done);
        }
        Commands::Undo { id, list } => {
            let store = ProposalStore::new();
            if list {
                let entries = store.list_ledger_entries();
                let json = serde_json::to_string_pretty(&entries)?;
                safe_println(&json);
            } else {
                emit_event(&AgentEvent::Thought {
                    content:
                        "Engaging Time-Travel Execution Ledger... Reverting applied modification..."
                            .to_string(),
                });
                match undo_last_proposal(&mcp, &store, id.as_deref()).await {
                    Ok(outcome) => {
                        emit_event(&AgentEvent::Token {
                            content: outcome.markdown_summary,
                        });
                        emit_event(&AgentEvent::Done);
                    }
                    Err(e) => {
                        emit_event(&AgentEvent::Error {
                            message: e.to_string(),
                        });
                        emit_event(&AgentEvent::Done);
                    }
                }
            }
        }
        Commands::Dispatch { command } => {
            match mcp
                .call_tool(
                    "hyprland_dispatch",
                    serde_json::json!({ "command": command }),
                )
                .await
            {
                Ok(output) => {
                    let json = serde_json::to_string(&output)?;
                    safe_println(&json);
                }
                Err(e) => {
                    safe_eprintln(&format!("Hyprland dispatch failed: {e}"));
                    std::process::exit(1);
                }
            }
        }
        Commands::Theme => {
            let theme = mcp
                .call_tool("theme_get", serde_json::json!({}))
                .await
                .unwrap_or_else(|_| read_fallback_theme_json());
            let canvas = mcp
                .call_tool("canvas_list_panels", serde_json::json!({}))
                .await
                .unwrap_or_else(|_| {
                    serde_json::json!({
                        "active_panel": null,
                        "panels": [],
                        "screensaver_path": null,
                        "undo_depth": 0
                    })
                });
            let combined = serde_json::json!({
                "theme": theme,
                "canvas": canvas,
            });
            safe_println(&serde_json::to_string(&combined)?);
        }
        Commands::CanvasDismiss => {
            let _ = mcp.call_tool("canvas_dismiss", serde_json::json!({})).await;
            safe_println(r#"{"dismissed":true}"#);
        }
        Commands::Open {
            target,
            dry_run,
            sandbox,
            trust,
            promote,
            canvas,
            pin,
            json,
        } => {
            let sandbox_policy = if sandbox {
                agent_bridge::SandboxPolicy::ForceSandbox
            } else if trust {
                agent_bridge::SandboxPolicy::TrustDirect
            } else {
                agent_bridge::SandboxPolicy::Auto
            };
            let opts = agent_bridge::OpenOptions {
                target,
                dry_run,
                sandbox_policy,
                promote_permanent: promote,
                render_canvas: canvas,
                pin_canvas: pin,
            };
            match agent_bridge::execute_intent_open(&opts).await {
                Ok(outcome) => {
                    if json {
                        safe_println(&serde_json::to_string_pretty(&outcome)?);
                    } else {
                        safe_println(&outcome.markdown_summary);
                    }
                }
                Err(e) => {
                    safe_eprintln(&format!("Smart Intent Opener failed: {e}"));
                    std::process::exit(1);
                }
            }
        }
        Commands::Annotations => {
            safe_println(&serde_json::to_string(&read_annotations_json())?);
        }
        Commands::InputAbort { reason } => {
            // Belt-and-suspenders: write the runtime sentinel file directly first so even
            // an in-flight input_act halts immediately, then notify sensor-array to clear annotations.
            let runtime_base = std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|v| !v.is_empty())
                .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
            let lock_dir = runtime_base.join("isolinear");
            let _ = std::fs::create_dir_all(&lock_dir);
            let _ = std::fs::write(
                lock_dir.join("gui_abort.lock"),
                serde_json::json!({ "aborted": true, "reason": reason }).to_string(),
            );
            if mcp.is_available() {
                let _ = mcp
                    .call_tool("input_abort", serde_json::json!({ "reason": reason }))
                    .await;
            }
            safe_println(&serde_json::json!({ "aborted": true, "reason": reason }).to_string());
        }
        Commands::CanvasAct { tool, args } => {
            let parsed_args: serde_json::Value = serde_json::from_str(&args).map_err(|e| {
                agent_bridge::AgentError::InvalidRequest(format!("Invalid JSON args: {e}"))
            })?;
            match agent_bridge::execute_hmi_action(&mcp, &tool, parsed_args).await {
                Ok(out) => safe_println(&serde_json::to_string(&out)?),
                Err(e) => {
                    safe_println(
                        &serde_json::json!({ "ok": false, "tool": tool, "error": e.to_string() })
                            .to_string(),
                    );
                    std::process::exit(1);
                }
            }
        }
        Commands::Context => {
            let summary = agent_bridge::planner::build_ambient_context_summary(&mcp).await;
            if summary.is_empty() {
                safe_println("No recent Downloads or Universal Memory errors detected.");
            } else {
                safe_println(&summary);
            }
        }
        Commands::Orders {
            list: _,
            run,
            enable,
            disable,
            delete,
            json,
        } => {
            handle_orders_command(
                &mcp,
                run.as_deref(),
                enable.as_deref(),
                disable.as_deref(),
                delete.as_deref(),
                json,
            )
            .await?;
        }
        Commands::Chips {
            query,
            kind,
            remote,
            install,
            verify,
            remove,
            json,
        } => {
            handle_chips_command(
                &mcp,
                query.as_deref(),
                kind.as_deref(),
                remote,
                install.as_deref(),
                verify.as_deref(),
                remove.as_deref(),
                json,
            )
            .await?;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn handle_chips_command(
    mcp: &McpClient,
    query: Option<&str>,
    kind: Option<&str>,
    sync_remote: bool,
    install: Option<&str>,
    verify: Option<&str>,
    remove: Option<&str>,
    json_out: bool,
) -> Result<()> {
    if let Some(target) = install {
        let out = mcp
            .call_tool(
                "chip_install",
                serde_json::json!({ "target": target, "activate": true }),
            )
            .await?;
        if json_out {
            safe_println(&serde_json::to_string(&serde_json::json!({
                "ok": !out.get("isError").and_then(serde_json::Value::as_bool).unwrap_or(false),
                "action": "install",
                "target": target,
                "result": out,
            }))?);
        } else {
            safe_println(&serde_json::to_string_pretty(&out)?);
        }
        return Ok(());
    }

    if let Some(chip_id) = verify {
        let out = mcp
            .call_tool("chip_verify", serde_json::json!({ "chip_id": chip_id }))
            .await?;
        if json_out {
            let ok = out
                .get("verified")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            safe_println(&serde_json::to_string(&serde_json::json!({
                "ok": ok,
                "action": "verify",
                "target": chip_id,
                "result": out,
            }))?);
        } else {
            safe_println(&serde_json::to_string_pretty(&out)?);
        }
        return Ok(());
    }

    if let Some(chip_id) = remove {
        let out = mcp
            .call_tool("chip_remove", serde_json::json!({ "chip_id": chip_id }))
            .await?;
        if json_out {
            safe_println(&serde_json::to_string(&serde_json::json!({
                "ok": !out.get("isError").and_then(serde_json::Value::as_bool).unwrap_or(false),
                "action": "remove",
                "target": chip_id,
                "result": out,
            }))?);
        } else {
            safe_println(&serde_json::to_string_pretty(&out)?);
        }
        return Ok(());
    }

    let search_out = if mcp.is_available() {
        let mut args = serde_json::json!({ "include_remote": sync_remote });
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            args["query"] = serde_json::json!(q);
        }
        if let Some(k) = kind.filter(|s| !s.trim().is_empty()) {
            args["kind"] = serde_json::json!(k);
        }
        mcp.call_tool("chip_search", args).await.ok()
    } else {
        None
    };

    let payload = search_out.unwrap_or_else(|| {
        let mgr = isolinear_core::ChipManager::new();
        let parsed_kind = kind.and_then(|k| isolinear_core::ChipKind::parse(k).ok());
        let chips = mgr.search_chips(query, parsed_kind);
        let cached = isolinear_core::load_cached_chip_index(
            &isolinear_core::default_chip_index_cache_path(),
        );
        let gallery =
            isolinear_core::merge_chip_gallery(&chips, cached.as_ref(), query, parsed_kind);
        serde_json::json!({
            "count": chips.len(),
            "gallery_count": gallery.len(),
            "install_dir": mgr.install_dir().to_string_lossy(),
            "chips": chips,
            "gallery": gallery,
            "remote_synced": false,
            "remote_error": if sync_remote { Some("sensor-array daemon offline") } else { None },
        })
    });

    if json_out {
        safe_println(&serde_json::to_string(&payload)?);
    } else if let Some(entries) = payload.get("gallery").and_then(serde_json::Value::as_array) {
        if entries.is_empty() {
            safe_println("No Isolinear Chips found.");
        } else {
            for e in entries {
                let id = e
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                let ver = e
                    .get("version")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("0.0.0");
                let kind_s = e
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown");
                let inst = e
                    .get("installed")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let verified = e
                    .get("runtime_verified")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let desc = e
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let status = if inst && verified {
                    "installed, holodeck-verified"
                } else if inst {
                    "installed"
                } else {
                    "available"
                };
                safe_println(&format!("- {id} v{ver} [{kind_s}] ({status}) — {desc}"));
            }
        }
    } else {
        safe_println(&serde_json::to_string_pretty(&payload)?);
    }
    Ok(())
}

async fn handle_orders_command(
    mcp: &McpClient,
    run: Option<&str>,
    enable: Option<&str>,
    disable: Option<&str>,
    delete: Option<&str>,
    json_out: bool,
) -> Result<()> {
    let val = if let Some(id) = run {
        mcp.call_tool("orders_run_now", serde_json::json!({ "id": id }))
            .await?
    } else if let Some(id) = enable {
        mcp.call_tool(
            "orders_toggle",
            serde_json::json!({ "id": id, "enabled": true }),
        )
        .await?
    } else if let Some(id) = disable {
        mcp.call_tool(
            "orders_toggle",
            serde_json::json!({ "id": id, "enabled": false }),
        )
        .await?
    } else if let Some(id) = delete {
        mcp.call_tool("orders_delete", serde_json::json!({ "id": id }))
            .await?
    } else {
        mcp.call_tool("orders_list", serde_json::json!({})).await?
    };

    if json_out || run.is_some() || enable.is_some() || disable.is_some() || delete.is_some() {
        safe_println(&serde_json::to_string_pretty(&val)?);
        return Ok(());
    }

    let orders = val
        .get("orders")
        .and_then(serde_json::Value::as_array)
        .map_or_default(Vec::clone);
    if orders.is_empty() {
        safe_println("No Standing Orders configured.");
        return Ok(());
    }
    for o in orders {
        let id = o
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let name = o
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let enabled = o
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let status = o
            .get("last_status")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("pending");
        let interval = o
            .get("interval_secs")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(60);
        let state = if enabled { "ON" } else { "PAUSED" };
        safe_println(&format!(
            "- {id} [{state} | {status} | every {interval}s] — {name}"
        ));
    }
    Ok(())
}

async fn handle_llm_status_command(json_out: bool) -> Result<()> {
    let (config, source) = agent_bridge::LlmConfig::resolve_with_source();
    let client = agent_bridge::LlmClient::new(config.clone());
    let online = client.is_available().await;
    if json_out {
        let models = if online {
            client.list_models().await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let payload = serde_json::json!({
            "online": online,
            "provider": config.provider.as_str(),
            "endpoint": config.endpoint,
            "model": config.model,
            "timeout_secs": config.timeout_secs,
            "api_key_configured": config.api_key.as_ref().is_some_and(|k| !k.trim().is_empty()),
            "source": source,
            "config_path": isolinear_core::default_llm_config_path().to_string_lossy(),
            "models": models,
        });
        safe_println(&serde_json::to_string(&payload)?);
        return Ok(());
    }
    if online {
        safe_println(&format!(
            "ONLINE: LLM endpoint {} (model: {}, provider: {}, source: {source})",
            config.endpoint,
            config.model,
            config.provider.as_str()
        ));
    } else {
        safe_println(&format!(
            "OFFLINE: LLM endpoint {} not responding (provider: {}, model: {}, source: {source}; heuristic fallback active)",
            config.endpoint,
            config.provider.as_str(),
            config.model
        ));
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    clippy::too_many_lines
)]
async fn handle_llm_command(
    provider: Option<&str>,
    endpoint: Option<&str>,
    model: Option<&str>,
    api_key: Option<&str>,
    timeout_secs: Option<u64>,
    num_ctx: Option<u64>,
    probe_models_only: bool,
    reset: bool,
    json_out: bool,
) -> Result<()> {
    let cfg_path = isolinear_core::default_llm_config_path();
    if reset {
        let removed = isolinear_core::reset_llm_config_at(&cfg_path)
            .map_err(|e| agent_bridge::AgentError::Mcp(e.to_string()))?;
        if json_out {
            safe_println(&serde_json::to_string_pretty(&serde_json::json!({
                "reset": removed,
                "config_path": cfg_path.to_string_lossy(),
            }))?);
        } else if removed {
            safe_println("Reset LLM configuration back to environment defaults.");
        } else {
            safe_println("No custom llm.json existed; already using environment defaults.");
        }
        return Ok(());
    }

    let (current, _) = agent_bridge::LlmConfig::resolve_with_source();
    let eff_provider_str = match provider {
        Some(p) => isolinear_core::normalize_llm_provider(p)
            .map_err(|e| agent_bridge::AgentError::Mcp(e.to_string()))?,
        None => current.provider.as_str().to_string(),
    };
    let eff_provider = agent_bridge::LlmProvider::from_str_opt(&eff_provider_str)
        .unwrap_or(agent_bridge::LlmProvider::Ollama);
    let eff_endpoint = endpoint.map_or_else(
        || {
            if eff_provider == current.provider {
                current.endpoint.clone()
            } else {
                isolinear_core::default_endpoint_for_provider(&eff_provider_str).to_string()
            }
        },
        |u| u.trim().trim_end_matches('/').to_string(),
    );
    let eff_model = model.map_or_else(
        || {
            if eff_provider == current.provider {
                current.model.clone()
            } else {
                isolinear_core::default_model_for_provider(&eff_provider_str).to_string()
            }
        },
        |m| m.trim().to_string(),
    );

    if probe_models_only {
        let eff_key = api_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| isolinear_core::load_provider_api_key(&cfg_path, &eff_provider_str))
            .or(current.api_key);
        let probe_cfg = agent_bridge::LlmConfig {
            endpoint: eff_endpoint.clone(),
            model: eff_model,
            api_key: eff_key,
            provider: eff_provider,
            timeout_secs: timeout_secs.unwrap_or(current.timeout_secs),
        };
        let client = agent_bridge::LlmClient::new(probe_cfg);
        let (online, models, error_msg) = match client.list_models().await {
            Ok(list) => (true, list, None),
            Err(e) => (false, Vec::new(), Some(e.to_string())),
        };
        if json_out {
            safe_println(&serde_json::to_string(&serde_json::json!({
                "online": online,
                "provider": eff_provider_str,
                "endpoint": eff_endpoint,
                "models": models,
                "error": error_msg,
            }))?);
        } else if online {
            for m in models {
                safe_println(&m);
            }
        } else {
            safe_eprintln(&format!(
                "Probe failed: {}",
                error_msg.unwrap_or_else(|| "endpoint unreachable".to_string())
            ));
            std::process::exit(1);
        }
        return Ok(());
    }

    let is_mutation = provider.is_some()
        || endpoint.is_some()
        || model.is_some()
        || api_key.is_some()
        || timeout_secs.is_some()
        || num_ctx.is_some();
    if !is_mutation {
        return handle_llm_status_command(json_out).await;
    }

    if let Some(key_raw) = api_key {
        isolinear_core::save_provider_api_key(&cfg_path, &eff_provider_str, Some(key_raw))
            .map_err(|e| agent_bridge::AgentError::Mcp(e.to_string()))?;
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let persisted = isolinear_core::PersistedLlmConfig {
        provider: eff_provider_str,
        endpoint: eff_endpoint,
        model: eff_model,
        timeout_secs: timeout_secs.unwrap_or(current.timeout_secs),
        num_ctx: num_ctx
            .or_else(|| isolinear_core::load_llm_config_from(&cfg_path).and_then(|c| c.num_ctx)),
        updated_at: now,
    };
    isolinear_core::save_llm_config_to(&cfg_path, &persisted)
        .map_err(|e| agent_bridge::AgentError::Mcp(e.to_string()))?;

    handle_llm_status_command(json_out).await
}

fn read_annotations_json() -> serde_json::Value {
    let state_base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".local/state"))
        })
        .unwrap_or_else(std::env::temp_dir);
    let path = state_base.join("isolinear/canvas/annotations.json");
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let expires_at = val
                .get("expires_at")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if expires_at == 0 || now <= expires_at {
                return val;
            }
        }
    }
    serde_json::json!({
        "annotations": [],
        "summary": "",
        "ttl_secs": 0,
        "revision": 0,
        "expires_at": 0
    })
}

fn read_fallback_theme_json() -> serde_json::Value {
    let path = std::env::var("ISOLINEAR_THEME_FILE").map_or_else(
        |_| {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .filter(|v| !v.is_empty())
                        .map(|h| std::path::PathBuf::from(h).join(".config"))
                })
                .unwrap_or_else(std::env::temp_dir)
                .join("isolinear/theme.json")
        },
        std::path::PathBuf::from,
    );
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            return val;
        }
    }
    serde_json::json!({
        "name": "abyssal_cyan",
        "bg": "#0a0b10",
        "bg_dark": "#06070a",
        "surface": "#12151f",
        "border": "#1c2132",
        "accent": "#00e5ff",
        "accent_alt": "#00b4d8",
        "purple": "#a371f7",
        "text": "#e6edf3",
        "muted": "#8b949e",
        "wallpaper_style": "grid",
        "screensaver_style": "starfield",
        "revision": 1
    })
}

async fn handle_apply_action(mcp: &McpClient, action: &str, target: Option<&str>) -> Result<()> {
    let thought = match action {
        "apply_git_patch" => "Applying verified patch diff to host repository working tree...",
        "restart_systemd_unit" => {
            "Dispatching transactional systemd unit restart over D-Bus and clearing Yellow Alert..."
        }
        "undo" | "rollback" => {
            "Engaging Time-Travel Execution Ledger... Reverting applied modification..."
        }
        _ => "Executing live bare-metal generation switch via nixos-rebuild switch...",
    };
    emit_event(&AgentEvent::Thought {
        content: thought.to_string(),
    });

    match execute_approved_proposal(mcp, &ProposalStore::new(), action, target).await {
        Ok(outcome) => {
            emit_event(&AgentEvent::Token {
                content: outcome.markdown_summary,
            });
            emit_event(&AgentEvent::Done);
        }
        Err(e) => {
            emit_event(&AgentEvent::Error {
                message: e.to_string(),
            });
            emit_event(&AgentEvent::Done);
        }
    }

    Ok(())
}
