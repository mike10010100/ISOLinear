//! Agent Execution Planner and Streamer for the Ambient HUD.

use crate::error::Result;
use crate::llm::{ChatMessage, LlmClient, LlmConfig, LlmTurnOutcome};
use crate::mcp_client::McpClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;

/// Real-time streaming event emitted to Quickshell HUD.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// Agent's inner reasoning / chain-of-thought (Subspace Violet).
    Thought {
        /// Content of the thought message.
        content: String,
    },
    /// Invocation of an MCP tool.
    ToolCall {
        /// Name of the invoked tool.
        name: String,
        /// JSON arguments passed to the tool.
        arguments: Value,
    },
    /// Result of an executed MCP tool.
    ToolResult {
        /// Name of the completed tool.
        name: String,
        /// Result output JSON from the tool.
        output: Value,
        /// Whether the tool execution resulted in an error.
        is_error: bool,
    },
    /// Streamed token for natural language response.
    Token {
        /// Content of the streamed token or markdown fragment.
        content: String,
    },
    /// Execution lifecycle completed.
    Done,
    /// Error message encountered during execution.
    Error {
        /// Human-readable error description.
        message: String,
    },
}

/// Emits an `AgentEvent` as an NDJSON line to stdout and flushes.
pub fn emit_event(event: &AgentEvent) {
    if let Ok(line) = serde_json::to_string(event) {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}

const MAX_LLM_TURNS: usize = 5;

/// Agent orchestrator executing requests and streaming events.
pub struct AgentOrchestrator {
    mcp: McpClient,
    llm: Option<LlmClient>,
}

impl AgentOrchestrator {
    /// Creates a new `AgentOrchestrator` with default LLM client.
    #[must_use]
    pub fn new(mcp: McpClient) -> Self {
        let llm = Some(LlmClient::new(LlmConfig::default()));
        Self { mcp, llm }
    }

    /// Creates a new `AgentOrchestrator` with an explicit LLM client.
    #[must_use]
    pub const fn with_llm(mcp: McpClient, llm: Option<LlmClient>) -> Self {
        Self { mcp, llm }
    }

    /// Evaluates a user prompt, executes necessary MCP tools, and streams events.
    pub async fn execute(&self, prompt: &str) -> Result<()> {
        if let Some(ref llm) = self.llm {
            if llm.is_available().await {
                return self.execute_with_llm(llm, prompt).await;
            }
        }
        self.execute_heuristic(prompt).await
    }

    async fn execute_with_llm(&self, llm: &LlmClient, prompt: &str) -> Result<()> {
        let model = &llm.config().model;
        emit_event(&AgentEvent::Thought {
            content: format!("Engaging ISOLinear Neural Inference Engine (`{model}`)..."),
        });

        // 1. Fetch available tools from sensor-array MCP daemon
        let mcp_tools = self.mcp.list_tools().await.unwrap_or_default();
        let function_defs: Vec<Value> = mcp_tools
            .iter()
            .map(crate::llm::mcp_tool_to_function_def)
            .collect();

        // 2. Prepare conversation history
        let system_prompt = "You are ISOLinear Computer, the ambient AI orchestrator of an immutable NixOS operating system.\n\
            You operate inside a Wayland desktop (Hyprland) with direct access to the Sensor Array (D-Bus, systemd, PipeWire, NetworkManager, Hyprland) and Holodeck sandboxing.\n\
            When asked to check telemetry, manage services, control media, or run tasks, invoke the available tools.\n\
            Always keep responses concise, direct, and formatted in clean GitHub-flavored markdown.";

        let mut messages = vec![
            ChatMessage::system(system_prompt),
            ChatMessage::user(prompt),
        ];

        // 3. Multi-turn execution loop (up to MAX_LLM_TURNS)
        for _turn in 0..MAX_LLM_TURNS {
            let outcome = match llm
                .stream_turn(&messages, &function_defs, |token| {
                    emit_event(&AgentEvent::Token {
                        content: token.to_string(),
                    });
                })
                .await
            {
                Ok(res) => res,
                Err(e) => {
                    emit_event(&AgentEvent::Thought {
                        content: format!(
                            "LLM inference error ({e}); falling back to heuristic engine..."
                        ),
                    });
                    return self.execute_heuristic(prompt).await;
                }
            };

            match outcome {
                LlmTurnOutcome::Finished { .. } => {
                    emit_event(&AgentEvent::Done);
                    return Ok(());
                }
                LlmTurnOutcome::ToolCalls { text, calls } => {
                    messages.push(ChatMessage::assistant(text, Some(calls.clone())));

                    for call in calls {
                        emit_event(&AgentEvent::Thought {
                            content: format!("Executing tool `{}` via Sensor Array...", call.name),
                        });
                        emit_event(&AgentEvent::ToolCall {
                            name: call.name.clone(),
                            arguments: call.arguments.clone(),
                        });

                        let res = self.mcp.call_tool(&call.name, call.arguments).await;
                        let (output_val, is_error) = match res {
                            Ok(output) => {
                                let is_err = output
                                    .get("isError")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                (output, is_err)
                            }
                            Err(e) => (json!({"error": e.to_string()}), true),
                        };

                        emit_event(&AgentEvent::ToolResult {
                            name: call.name.clone(),
                            output: output_val.clone(),
                            is_error,
                        });

                        let content_str = serde_json::to_string(&output_val).unwrap_or_default();
                        messages.push(ChatMessage::tool(content_str));
                    }
                }
            }
        }

        emit_event(&AgentEvent::Done);
        Ok(())
    }

    /// Evaluates a user prompt using deterministic heuristic pattern matching.
    #[allow(clippy::too_many_lines)]
    pub async fn execute_heuristic(&self, prompt: &str) -> Result<()> {
        let p_lower = prompt.trim().to_lowercase();

        // 1. Network / Wi-Fi / VPN queries
        if p_lower.contains("wifi")
            || p_lower.contains("wi-fi")
            || p_lower.contains("wireless")
            || (p_lower.contains("scan") && !p_lower.contains("virus"))
        {
            self.handle_wifi_scan().await?;
        } else if p_lower.contains("network")
            || has_word(&p_lower, "ip")
            || p_lower.contains("ip4")
            || p_lower.contains("ipv4")
            || p_lower.contains("interface")
            || has_word(&p_lower, "vpn")
            || p_lower.contains("wireguard")
        {
            self.handle_network_status().await?;
        }
        // 2. Power / battery queries
        else if p_lower.contains("power")
            || p_lower.contains("battery")
            || p_lower.contains("charge")
            || has_word(&p_lower, "ac")
            || p_lower.contains("ac-power")
            || p_lower.contains("ac adapter")
        {
            self.handle_power_status().await?;
        }
        // 3. Audio / volume / media controls
        else if p_lower.contains("mute") || p_lower.contains("unmute") {
            let mute = !p_lower.contains("unmute");
            self.handle_audio_mute(mute).await?;
        } else if p_lower.contains("volume")
            || p_lower.contains("sound")
            || p_lower.contains("audio")
        {
            if let Some(vol) = extract_volume_level(&p_lower) {
                self.handle_audio_volume(vol).await?;
            } else {
                self.handle_audio_status().await?;
            }
        } else if has_word(&p_lower, "play")
            || has_word(&p_lower, "pause")
            || has_word(&p_lower, "next")
            || has_word(&p_lower, "previous")
            || has_word(&p_lower, "prev")
            || has_word(&p_lower, "stop")
        {
            let action = if has_word(&p_lower, "pause") {
                "pause"
            } else if has_word(&p_lower, "next") {
                "next"
            } else if has_word(&p_lower, "previous") || has_word(&p_lower, "prev") {
                "previous"
            } else if has_word(&p_lower, "stop") {
                "stop"
            } else {
                "play"
            };
            self.handle_media_control(action).await?;
        }
        // 4. Universal Memory & Audit Trail (Layer 5) - Retrospective queries & recent failures
        else if p_lower.contains("timeline")
            || p_lower.contains("audit")
            || (p_lower.contains("history") && !p_lower.contains("browser"))
            || (p_lower.contains("fail")
                && (p_lower.contains("build")
                    || p_lower.contains("recent")
                    || p_lower.contains("why")
                    || p_lower.contains("ago")
                    || p_lower.contains("command")))
            || (p_lower.contains("recent")
                && (p_lower.contains("error")
                    || p_lower.contains("event")
                    || p_lower.contains("action")))
            || (p_lower.contains("error") && p_lower.contains("ago"))
            || p_lower.contains("minutes ago")
            || p_lower.contains("hours ago")
        {
            self.handle_timeline_query(prompt, &p_lower).await?;
        }
        // 5. Systemd services & journal logs
        else if p_lower.contains("log") || p_lower.contains("journal") {
            let unit =
                extract_unit_name(prompt).unwrap_or_else(|| "sensor-array.service".to_string());
            self.handle_unit_logs(&unit).await?;
        } else if p_lower.contains("systemd")
            || has_word(&p_lower, "unit")
            || has_word(&p_lower, "units")
            || has_word(&p_lower, "service")
            || has_word(&p_lower, "services")
            || p_lower.contains("failure")
        {
            self.handle_systemd_status().await?;
        }
        // Multi-window agentic workspace layout synthesis & orchestration
        else if p_lower.contains("debugging environment")
            || p_lower.contains("dev environment")
            || p_lower.contains("set up my")
            || p_lower.contains("setup environment")
            || p_lower.contains("setup workspace")
            || p_lower.contains("organize workspace")
            || p_lower.contains("layout workspace")
        {
            self.handle_workspace_layout_synthesis().await?;
        }
        // 6. Hyprland windows & workspaces
        else if p_lower.contains("window")
            || p_lower.contains("workspace")
            || has_word(&p_lower, "app")
            || has_word(&p_lower, "apps")
            || p_lower.contains("application")
        {
            self.handle_hyprland_state().await?;
        }
        // 6. Simulation & MicroVM
        else if p_lower.contains("simulate")
            || p_lower.contains("microvm")
            || p_lower.contains("vm test")
        {
            self.handle_vm_simulation().await?;
        }
        // 7. General / fallback assistance
        else {
            self.handle_general_query(prompt).await?;
        }

        emit_event(&AgentEvent::Done);
        Ok(())
    }

    async fn handle_network_status(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Querying NetworkManager via D-Bus for connection state, interface IPv4 addresses, and active VPN tunnels...".to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "network_get_status".to_string(),
            arguments: serde_json::json!({}),
        });

        let res = self
            .mcp
            .call_tool("network_get_status", serde_json::json!({}))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "network_get_status".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let state = output
                    .get("state")
                    .and_then(|s| s.as_str())
                    .unwrap_or("unknown");
                let mut lines = Vec::new();
                lines.push(format!("### Network Telemetry (`{state}`)\n"));

                if let Some(devices) = output.get("devices").and_then(|d| d.as_array()) {
                    for dev in devices {
                        let iface = dev.get("interface").and_then(|i| i.as_str()).unwrap_or("?");
                        let dev_type = dev
                            .get("device_type")
                            .and_then(|t| t.as_str())
                            .unwrap_or("?");
                        let dev_state = dev.get("state").and_then(|s| s.as_str()).unwrap_or("?");
                        let ips = dev
                            .get("ip4_addresses")
                            .and_then(|a| a.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        let gw = dev
                            .get("gateway")
                            .and_then(|g| g.as_str())
                            .unwrap_or("none");

                        lines.push(format!(
                            "* **`{iface}`** ({dev_type}, {dev_state}): IP `{ips}`, Gateway `{gw}`"
                        ));
                    }
                }

                if let Some(vpns) = output.get("vpn_connections").and_then(|v| v.as_array()) {
                    if vpns.is_empty() {
                        lines.push("\n* **VPN Tunnels**: No active tunnels detected.".to_string());
                    } else {
                        lines.push("\n* **Active VPN Tunnels**:".to_string());
                        for vpn in vpns {
                            let id = vpn.get("id").and_then(|i| i.as_str()).unwrap_or("vpn");
                            lines.push(format!("  - `{id}`"));
                        }
                    }
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "network_get_status".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Network telemetry query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_wifi_scan(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content:
                "Initiating wireless frequency scan via NetworkManager Device.Wireless interface..."
                    .to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "network_scan_wifi".to_string(),
            arguments: serde_json::json!({}),
        });

        let res = self
            .mcp
            .call_tool("network_scan_wifi", serde_json::json!({}))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "network_scan_wifi".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let iface = output
                    .get("device")
                    .and_then(|d| d.as_str())
                    .unwrap_or("none");
                let mut lines = Vec::new();
                lines.push(format!("### Wi-Fi Frequency Scan (Interface `{iface}`)\n"));

                let aps = output
                    .get("access_points")
                    .and_then(|a| a.as_array())
                    .cloned()
                    .unwrap_or_default();
                if aps.is_empty() {
                    lines.push("No wireless access points discovered or wireless device unavailable on this hardware node.".to_string());
                } else {
                    for ap in aps {
                        let ssid = ap
                            .get("ssid")
                            .and_then(|s| s.as_str())
                            .unwrap_or("<hidden>");
                        let strength = ap.get("strength").and_then(Value::as_u64).unwrap_or(0);
                        let sec = ap
                            .get("security")
                            .and_then(|s| s.as_str())
                            .unwrap_or("Open");
                        let freq = ap.get("frequency_mhz").and_then(Value::as_u64).unwrap_or(0);
                        lines.push(format!("* **{ssid}** — Signal: `{strength}%` | Security: `{sec}` | Frequency: `{freq} MHz`"));
                    }
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "network_scan_wifi".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Wi-Fi scan failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_power_status(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Inspecting UPower D-Bus bus for battery chemistry, discharge rate, and AC line state...".to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "power_get_status".to_string(),
            arguments: serde_json::json!({}),
        });

        let res = self
            .mcp
            .call_tool("power_get_status", serde_json::json!({}))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "power_get_status".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let on_bat = output
                    .get("on_battery")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let power_mode = if on_bat {
                    "Battery Power"
                } else {
                    "AC Line Online"
                };
                let mut lines = Vec::new();
                lines.push(format!("### Power & Energy Status (`{power_mode}`)\n"));

                if let Some(devices) = output.get("devices").and_then(|d| d.as_array()) {
                    for dev in devices {
                        let dtype = dev
                            .get("device_type")
                            .and_then(|t| t.as_str())
                            .unwrap_or("device");
                        let pct = dev
                            .get("percentage")
                            .and_then(Value::as_f64)
                            .unwrap_or(100.0);
                        let state = dev
                            .get("state")
                            .and_then(|s| s.as_str())
                            .unwrap_or("unknown");
                        lines.push(format!("* **{dtype}**: `{pct:.1}%` ({state})"));
                    }
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "power_get_status".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Power telemetry query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_audio_status(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Checking PipeWire default sink volume and active session MPRIS players..."
                .to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "audio_get_status".to_string(),
            arguments: serde_json::json!({}),
        });

        let res = self
            .mcp
            .call_tool("audio_get_status", serde_json::json!({}))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_get_status".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let vol = output
                    .get("sink_volume")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let muted = output
                    .get("sink_muted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mute_str = if muted { "MUTED" } else { "ACTIVE" };

                let mut lines = Vec::new();
                lines.push(format!(
                    "### Audio & Media Status\n* **Master Sink Volume**: `{:.0}%` ({mute_str})",
                    vol * 100.0
                ));

                if let Some(players) = output.get("media_players").and_then(|p| p.as_array()) {
                    if players.is_empty() {
                        lines.push(
                            "* **Media Players**: None detected on user session bus.".to_string(),
                        );
                    } else {
                        lines.push("* **Active Media Players**:".to_string());
                        for p in players {
                            let name = p.get("player").and_then(|s| s.as_str()).unwrap_or("player");
                            let status = p
                                .get("playback_status")
                                .and_then(|s| s.as_str())
                                .unwrap_or("Unknown");
                            let title = p
                                .get("title")
                                .and_then(|t| t.as_str())
                                .unwrap_or("No track");
                            lines.push(format!("  - **{name}** (`{status}`): {title}"));
                        }
                    }
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_get_status".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Audio status query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_audio_volume(&self, volume: f64) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: format!("Dispatching volume change to {volume:.2} via WirePlumber wpctl..."),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "audio_set_volume".to_string(),
            arguments: serde_json::json!({ "volume": volume }),
        });

        let res = self
            .mcp
            .call_tool("audio_set_volume", serde_json::json!({ "volume": volume }))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_set_volume".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "Master audio output volume set to **{:.0}%**.",
                        volume * 100.0
                    ),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_set_volume".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to set audio volume: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_audio_mute(&self, mute: bool) -> Result<()> {
        let action_str = if mute { "muting" } else { "unmuting" };
        emit_event(&AgentEvent::Thought {
            content: format!("Dispatching {action_str} action to default audio sink..."),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "audio_set_volume".to_string(),
            arguments: serde_json::json!({ "mute": mute }),
        });

        let res = self
            .mcp
            .call_tool("audio_set_volume", serde_json::json!({ "mute": mute }))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_set_volume".to_string(),
                    output,
                    is_error: false,
                });
                let status_label = if mute { "muted" } else { "unmuted" };
                emit_event(&AgentEvent::Token {
                    content: format!("Audio sink successfully **{status_label}**."),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "audio_set_volume".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Audio mute toggle failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_media_control(&self, action: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: format!(
                "Broadcasting MPRIS media action '{action}' across active session players..."
            ),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "media_control".to_string(),
            arguments: serde_json::json!({ "action": action }),
        });

        let res = self
            .mcp
            .call_tool("media_control", serde_json::json!({ "action": action }))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "media_control".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "Media playback action **`{action}`** dispatched successfully."
                    ),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "media_control".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Media playback control failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_unit_logs(&self, unit: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: format!("Extracting recent systemd journal log entries for unit '{unit}'..."),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "systemd_get_unit_logs".to_string(),
            arguments: serde_json::json!({ "scope": "user", "name": unit, "lines": 10 }),
        });

        let res = self
            .mcp
            .call_tool(
                "systemd_get_unit_logs",
                serde_json::json!({ "scope": "user", "name": unit, "lines": 10 }),
            )
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_get_unit_logs".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let mut lines = Vec::new();
                lines.push(format!(
                    "### Journal Logs for `{unit}` (Recent 10 entries)\n```text"
                ));
                if let Some(entries) = output.as_array() {
                    for entry in entries {
                        if let Some(text) = entry.as_str() {
                            lines.push(text.to_string());
                        }
                    }
                }
                lines.push("```".to_string());

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_get_unit_logs".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to retrieve journal logs for '{unit}': {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_systemd_status(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Enumerating active systemd units via D-Bus manager...".to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "systemd_list_units".to_string(),
            arguments: serde_json::json!({ "scope": "user" }),
        });

        let res = self
            .mcp
            .call_tool("systemd_list_units", serde_json::json!({ "scope": "user" }))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_list_units".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let units = output.as_array().cloned().unwrap_or_default();
                let mut lines = Vec::new();
                lines.push(format!(
                    "### Active User Systemd Units (Total: {})\n",
                    units.len()
                ));
                for u in units.iter().take(8) {
                    let name = u.get("name").and_then(|n| n.as_str()).unwrap_or("unit");
                    let state = u
                        .get("active_state")
                        .and_then(|s| s.as_str())
                        .unwrap_or("unknown");
                    let sub = u.get("sub_state").and_then(|s| s.as_str()).unwrap_or("");
                    lines.push(format!("* **`{name}`**: `{state}` ({sub})"));
                }
                if units.len() > 8 {
                    lines.push(format!("* *(and {} other units...)*", units.len() - 8));
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_list_units".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to enumerate systemd units: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_hyprland_state(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Querying Hyprland Wayland IPC for workspace topologies and open windows..."
                .to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "hyprland_get_windows".to_string(),
            arguments: serde_json::json!({}),
        });

        let res = self
            .mcp
            .call_tool("hyprland_get_windows", serde_json::json!({}))
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "hyprland_get_windows".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let windows = output.as_array().cloned().unwrap_or_default();
                let mut lines = Vec::new();
                lines.push(format!(
                    "### Hyprland Workspace Composition (Open Windows: {})\n",
                    windows.len()
                ));

                if windows.is_empty() {
                    lines.push("No application windows currently tiled or floating.".to_string());
                } else {
                    for w in windows {
                        let title = w
                            .get("title")
                            .and_then(|t| t.as_str())
                            .unwrap_or("Untitled");
                        let class = w.get("class").and_then(|c| c.as_str()).unwrap_or("unknown");
                        let ws = w
                            .get("workspace_id")
                            .or_else(|| w.get("workspace"))
                            .and_then(Value::as_i64)
                            .unwrap_or(1);
                        lines.push(format!("* **{title}** (`{class}`) — Workspace `{ws}`"));
                    }
                }

                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "hyprland_get_windows".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to query Hyprland windows: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_workspace_layout_synthesis(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Synthesizing development workspace environment: allocating dedicated workspace 2, launching Neovim code editor, live server logs terminal, and local preview browser...".to_string(),
        });

        let steps = [
            ("workspace 2", "Switching to dedicated workspace 2"),
            ("exec kitty -e nvim", "Launching code editor in terminal"),
            ("exec kitty", "Launching secondary terminal for server logs"),
            (
                "exec xdg-open http://localhost:3000",
                "Launching local web preview",
            ),
        ];

        let mut all_succeeded = true;

        for (cmd, _desc) in steps {
            emit_event(&AgentEvent::ToolCall {
                name: "hyprland_dispatch".to_string(),
                arguments: serde_json::json!({ "command": cmd }),
            });

            let res = self
                .mcp
                .call_tool("hyprland_dispatch", serde_json::json!({ "command": cmd }))
                .await;

            match res {
                Ok(output) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "hyprland_dispatch".to_string(),
                        output,
                        is_error: false,
                    });
                }
                Err(e) => {
                    all_succeeded = false;
                    emit_event(&AgentEvent::ToolResult {
                        name: "hyprland_dispatch".to_string(),
                        output: serde_json::json!({ "error": e.to_string() }),
                        is_error: true,
                    });
                }
            }
        }

        if all_succeeded {
            emit_event(&AgentEvent::Token {
                content: "### Workspace Layout Synthesized\n\n* **Workspace 2**: Switched active workspace\n* **Primary Tile**: Neovim development environment (`kitty -e nvim`)\n* **Secondary Tile**: Split terminal for live server logs (`kitty`)\n* **Tiled Viewport**: Browser preview targeting `http://localhost:3000`".to_string(),
            });
        } else {
            emit_event(&AgentEvent::Token {
                content: "### Workspace Layout Synthesis Partially Failed\n\nOne or more Hyprland dispatch operations encountered an error. Please verify compositor status.".to_string(),
            });
        }

        Ok(())
    }

    async fn handle_vm_simulation(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Launching Holodeck MicroVM simulation for .#vm to validate systemd boot targets and configuration safety...".to_string(),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "holodeck_test_vm".to_string(),
            arguments: serde_json::json!({ "flake_ref": ".#vm", "timeout_secs": 60 }),
        });

        let res = self
            .mcp
            .call_tool(
                "holodeck_test_vm",
                serde_json::json!({ "flake_ref": ".#vm", "timeout_secs": 60 }),
            )
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_test_vm".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let success = output
                    .get("passed")
                    .or_else(|| output.get("success"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let boot_time = output
                    .get("boot_time_secs")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);

                let content = if success {
                    format!(
                        "### Holodeck MicroVM Simulation: `PASSED`\n\
                        * **Target**: `.#vm`\n\
                        * **Boot Time**: `{boot_time:.2}s`\n\
                        * **System Validation**: All systemd boot milestones reached with host inviolability intact.\n\n\
                        ```diff\n\
                        + System generation verified clean in isolated QEMU MicroVM\n\
                        + Ready for bare-metal switch\n\
                        ```"
                    )
                } else {
                    let log_excerpt = output
                        .get("log_excerpt")
                        .and_then(Value::as_str)
                        .unwrap_or("No logs available");
                    let summary = output
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("Simulation failed to reach target milestones");
                    format!(
                        "### Holodeck MicroVM Simulation: `FAILED`\n\
                        * **Target**: `.#vm`\n\
                        * **Failure Reason**: {summary}\n\n\
                        ```diff\n\
                        - System generation failed boot verification\n\
                        - Do NOT switch on bare metal\n\
                        ```\n\
                        **Console Log Excerpt**:\n```text\n{log_excerpt}\n```"
                    )
                };

                emit_event(&AgentEvent::Token { content });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_test_vm".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("MicroVM simulation execution failed: {e}"),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_timeline_query(&self, _prompt: &str, p_lower: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Querying Universal Memory audit trail (`timeline.db`) for retrospective event telemetry...".to_string(),
        });

        let since_seconds_ago = extract_since_seconds(p_lower).or_else(|| {
            if p_lower.contains("recent") || p_lower.contains("ago") {
                Some(1800)
            } else {
                None
            }
        });

        let only_errors = p_lower.contains("fail") || p_lower.contains("error");

        let search = if p_lower.contains("sand") || p_lower.contains("holodeck") {
            Some("holodeck".to_string())
        } else if p_lower.contains("systemd") || p_lower.contains("service") {
            Some("systemd".to_string())
        } else if p_lower.contains("network") {
            Some("network".to_string())
        } else {
            None
        };

        let mut args = serde_json::json!({
            "limit": 15,
        });

        if let Some(since) = since_seconds_ago {
            args["since_seconds_ago"] = serde_json::json!(since);
        }
        if only_errors {
            args["only_errors"] = serde_json::json!(true);
        }
        if let Some(ref s) = search {
            args["search"] = serde_json::json!(s);
        }

        emit_event(&AgentEvent::ToolCall {
            name: "timeline_query".to_string(),
            arguments: args.clone(),
        });

        let res = self.mcp.call_tool("timeline_query", args).await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "timeline_query".to_string(),
                    output: output.clone(),
                    is_error: false,
                });

                let events: Vec<Value> = output
                    .as_array()
                    .cloned()
                    .or_else(|| output.as_str().and_then(|s| serde_json::from_str(s).ok()))
                    .unwrap_or_default();

                let window_desc = match since_seconds_ago {
                    Some(s) if s >= 3600 => format!("past {} hr(s)", s / 3600),
                    Some(s) if s >= 60 => format!("past {} min(s)", s / 60),
                    Some(s) => format!("past {s} sec(s)"),
                    None => "recent events".to_string(),
                };

                if events.is_empty() {
                    let err_filter = if only_errors { " (failures only)" } else { "" };
                    emit_event(&AgentEvent::Token {
                        content: format!(
                            "### Universal Memory Audit Trail\n\
                            * **Time Window**: {window_desc}{err_filter}\n\
                            * **Results**: No matching events recorded in `timeline.db`."
                        ),
                    });
                } else {
                    let mut lines = Vec::new();
                    lines.push(format!(
                        "### Universal Memory Audit Trail (`{}` events, {})\n",
                        events.len(),
                        window_desc
                    ));

                    for (idx, ev) in events.iter().enumerate() {
                        let action = ev
                            .get("action")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        let status = ev.get("status").and_then(Value::as_str).unwrap_or("info");
                        let iso_ts = ev
                            .get("iso_timestamp")
                            .and_then(Value::as_str)
                            .unwrap_or("?");
                        let dur = ev.get("duration_ms").and_then(Value::as_u64);
                        let source = ev
                            .get("source")
                            .and_then(Value::as_str)
                            .unwrap_or("sensor-array");
                        let dur_str = dur.map(|d| format!(", {d}ms")).unwrap_or_default();
                        let status_badge = if status == "error" {
                            "`FAILED`"
                        } else if status == "success" {
                            "`SUCCESS`"
                        } else {
                            "`INFO`"
                        };

                        lines.push(format!(
                            "{}. **{}** — `{}` ({status_badge}{dur_str}) `[{source}]`",
                            idx + 1,
                            iso_ts,
                            action
                        ));

                        if let Some(details) = ev.get("details") {
                            if let Some(err_msg) = details.get("error").and_then(Value::as_str) {
                                lines.push(format!("   - **Error Details**: `{err_msg}`"));
                            } else if let Some(out_msg) =
                                details.get("output").and_then(Value::as_str)
                            {
                                let first_line = out_msg.lines().next().unwrap_or(out_msg).trim();
                                if !first_line.is_empty() {
                                    lines.push(format!("   - **Diagnostic**: `{first_line}`"));
                                }
                            } else if let Some(stderr) =
                                details.get("stderr").and_then(Value::as_str)
                            {
                                if !stderr.is_empty() {
                                    lines.push(format!("   - **Stderr**: `{}`", stderr.trim()));
                                }
                            } else if let Some(summary) =
                                details.get("summary").and_then(Value::as_str)
                            {
                                lines.push(format!("   - **Summary**: {summary}"));
                            }
                        }
                    }

                    emit_event(&AgentEvent::Token {
                        content: lines.join("\n"),
                    });
                }
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "timeline_query".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Timeline query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_general_query(&self, prompt: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: format!("Analyzing instruction: '{prompt}' against available system telemetry and control capabilities..."),
        });

        // Query available MCP tools to present live context
        let tools = self.mcp.list_tools().await.unwrap_or_default();
        let tool_names: Vec<String> = tools
            .iter()
            .filter_map(|t| {
                t.get("name")
                    .and_then(|n| n.as_str())
                    .map(ToString::to_string)
            })
            .collect();

        emit_event(&AgentEvent::Token {
            content: format!(
                "**ISOLinear Ambient Computer** online and listening.\n\n\
                * **Received Request**: \"{prompt}\"\n\
                * **Active Sensor Array Surfaces** ({} tools online): {}\n\n\
                Try commands like:\n\
                - *\"Inspect network status & VPNs\"*\n\
                - *\"Scan Wi-Fi access points\"*\n\
                - *\"Check battery discharge and power state\"*\n\
                - *\"Show failed systemd units and logs\"*\n\
                - *\"Adjust volume to 80% / mute audio\"*\n\
                - *\"Simulate system update in MicroVM\"*",
                tool_names.len(),
                tool_names.join(", ")
            ),
        });
        Ok(())
    }
}

fn extract_volume_level(text: &str) -> Option<f64> {
    for word in text.split_whitespace() {
        let is_pct = word.ends_with('%');
        let cleaned: String = word
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(num) = cleaned.parse::<f64>() {
            let val = if is_pct || num > 1.5 {
                num / 100.0
            } else {
                num
            };
            return Some(val.clamp(0.0, 1.5));
        }
    }
    None
}

fn extract_unit_name(text: &str) -> Option<String> {
    for word in text.split_whitespace() {
        let is_unit = std::path::Path::new(word).extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("service")
                || ext.eq_ignore_ascii_case("target")
                || ext.eq_ignore_ascii_case("timer")
        });
        if is_unit {
            return Some(word.to_string());
        }
    }
    None
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-')
        .any(|w| w == word)
}

fn extract_since_seconds(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let cleaned: String = word.chars().filter(char::is_ascii_digit).collect();
        if let Ok(num) = cleaned.parse::<u64>() {
            if let Some(next) = words.get(i + 1) {
                let next_low = next.to_lowercase();
                if next_low.starts_with("min") {
                    return Some(num.saturating_mul(60));
                } else if next_low.starts_with("hour") || next_low.starts_with("hr") {
                    return Some(num.saturating_mul(3600));
                } else if next_low.starts_with("sec") {
                    return Some(num);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_since_seconds() {
        assert_eq!(
            extract_since_seconds("why did my build fail 20 minutes ago?"),
            Some(1200)
        );
        assert_eq!(
            extract_since_seconds("show failures from 2 hours ago"),
            Some(7200)
        );
        assert_eq!(
            extract_since_seconds("events in the last 45 seconds"),
            Some(45)
        );
        assert_eq!(extract_since_seconds("show systemd status"), None);
    }

    #[test]
    fn test_layout_intent_keywords() {
        let prompts = [
            "set up my debugging environment",
            "dev environment setup",
            "setup workspace for full stack",
            "layout workspace",
            "organize workspace",
        ];
        for p in prompts {
            let p_lower = p.to_lowercase();
            let matches = p_lower.contains("debugging environment")
                || p_lower.contains("dev environment")
                || p_lower.contains("set up my")
                || p_lower.contains("setup environment")
                || p_lower.contains("setup workspace")
                || p_lower.contains("organize workspace")
                || p_lower.contains("layout workspace");
            assert!(
                matches,
                "Prompt '{p}' should match layout synthesis heuristic"
            );
        }
    }
}
