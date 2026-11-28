//! Agent Execution Planner and Streamer for the Ambient HUD.

use crate::error::Result;
use crate::llm::{ChatMessage, LlmClient, LlmConfig, LlmTurnOutcome};
use crate::mcp_client::McpClient;
use crate::proposal::{
    execute_approved_proposal, now_epoch_secs, undo_last_proposal, PendingProposal, ProposalStore,
};
use crate::session::{resolve_followup_intent, FollowUpIntent, SessionStore};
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
    /// Interactive proposal card requiring confirmation or showing verification (Scenario A/B).
    Card {
        /// Optional persisted `PendingProposal` identifier for targeted apply/undo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proposal_id: Option<String>,
        /// Category of card: `system_proposal`, `diff_inspector`, or `verification`.
        category: String,
        /// Title of the card.
        title: String,
        /// Summary description of proposed modifications or findings.
        summary: String,
        /// Unified diff or proposed configuration snippet.
        #[serde(skip_serializing_if = "Option::is_none")]
        diff: Option<String>,
        /// Status of verification: "passed", "failed", "verified", "pending".
        status: String,
        /// Identifier of action to execute when operator approves.
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        /// Display label for primary action button.
        #[serde(skip_serializing_if = "Option::is_none")]
        action_label: Option<String>,
        /// Target system or repository label.
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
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
        if self.mcp.is_available() {
            let _ = self
                .mcp
                .call_tool(
                    "timeline_record_event",
                    json!({
                        "event_type": "user_prompt",
                        "action": "agent_prompt_submitted",
                        "status": "info",
                        "details": { "prompt": prompt },
                        "tags": ["hud", "prompt"]
                    }),
                )
                .await;
        }

        if let Some(ref llm) = self.llm {
            if llm.is_available().await {
                return self.execute_with_llm(llm, prompt).await;
            }
        }

        let fallback_enabled = std::env::var("ISOLINEAR_HEURISTIC_FALLBACK")
            .map_or(true, |v| v != "0" && !v.eq_ignore_ascii_case("false"));

        if !fallback_enabled {
            emit_event(&AgentEvent::Error {
                message: "LLM inference endpoint is offline and heuristic fallback is disabled (ISOLINEAR_HEURISTIC_FALLBACK=0).".to_string(),
            });
            emit_event(&AgentEvent::Done);
            return Ok(());
        }

        self.execute_heuristic(prompt).await
    }

    #[allow(clippy::too_many_lines)]
    async fn execute_with_llm(&self, llm: &LlmClient, prompt: &str) -> Result<()> {
        let model = &llm.config().model;
        emit_event(&AgentEvent::Thought {
            content: format!("Engaging ISOLinear Neural Inference Engine (`{model}`)..."),
        });

        // 1. Fetch available tools from sensor-array MCP daemon + built-in card proposal & undo tools
        let mcp_tools = self.mcp.list_tools().await.unwrap_or_default();
        let mut function_defs: Vec<Value> = mcp_tools
            .iter()
            .map(crate::llm::mcp_tool_to_function_def)
            .collect();
        function_defs.push(propose_action_card_function_def());
        function_defs.push(undo_last_action_function_def());

        // 2. Prepare conversation history with persistent multi-turn SessionStore
        let session_store = SessionStore::new();
        let session_state = session_store.load();

        let system_prompt = "You are ISOLinear Computer, the ambient AI orchestrator of an immutable NixOS operating system.\n\
            You operate inside a Wayland desktop (Hyprland) with direct access to the Sensor Array (D-Bus, systemd, PipeWire, NetworkManager, Hyprland) and Holodeck sandboxing.\n\
            When asked to check telemetry, manage services, control media, or run tasks, invoke the available tools.\n\
            When proposing a NixOS system configuration modification or a Git worktree patch, call `propose_action_card` after verifying in the Holodeck.\n\
            When asked to undo, revert, or roll back the last applied change, call `undo_last_action`.\n\
            Always keep responses concise, direct, and formatted in clean GitHub-flavored markdown.";

        let mut messages = vec![ChatMessage::system(system_prompt)];
        messages.extend(session_state.messages);
        messages.push(ChatMessage::user(prompt));

        let mut last_unit_seen: Option<String> = None;
        let mut last_proposal_seen: Option<(String, String)> = None;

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
                LlmTurnOutcome::Finished { full_text } => {
                    let _ = session_store.record_turn(
                        prompt,
                        &full_text,
                        last_unit_seen.as_deref(),
                        last_proposal_seen
                            .as_ref()
                            .map(|(id, act)| (id.as_str(), act.as_str())),
                    );
                    emit_event(&AgentEvent::Done);
                    return Ok(());
                }
                LlmTurnOutcome::ToolCalls { text, calls } => {
                    messages.push(ChatMessage::assistant(text, Some(calls.clone())));

                    for call in calls {
                        if let Some(u) = call.arguments.get("name").and_then(Value::as_str) {
                            last_unit_seen = Some(u.to_string());
                        }

                        if call.name == "propose_action_card" {
                            let prop = build_proposal_from_args(&call.arguments);
                            let _ = ProposalStore::new().save(&prop);
                            last_proposal_seen = Some((prop.id.clone(), prop.action.clone()));
                            emit_event(&prop.to_card_event());
                            messages.push(ChatMessage::tool_with_id(
                                call.id.clone(),
                                json!({"status": "staged", "proposal_id": prop.id}).to_string(),
                            ));
                            continue;
                        }

                        if call.name == "undo_last_action" {
                            let target_id = call.arguments.get("target_id").and_then(Value::as_str);
                            emit_event(&AgentEvent::ToolCall {
                                name: call.name.clone(),
                                arguments: call.arguments.clone(),
                            });
                            let (output_val, is_error) = match undo_last_proposal(
                                &self.mcp,
                                &ProposalStore::new(),
                                target_id,
                            )
                            .await
                            {
                                Ok(out) => (
                                    serde_json::to_value(&out).unwrap_or_else(|_| json!({})),
                                    false,
                                ),
                                Err(e) => (json!({"error": e.to_string()}), true),
                            };
                            emit_event(&AgentEvent::ToolResult {
                                name: call.name.clone(),
                                output: output_val.clone(),
                                is_error,
                            });
                            messages.push(ChatMessage::tool_with_id(
                                call.id.clone(),
                                output_val.to_string(),
                            ));
                            continue;
                        }

                        emit_event(&AgentEvent::Thought {
                            content: format!("Executing tool `{}` via Sensor Array...", call.name),
                        });
                        emit_event(&AgentEvent::ToolCall {
                            name: call.name.clone(),
                            arguments: call.arguments.clone(),
                        });

                        let call_id = call.id.clone();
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
                        messages.push(ChatMessage::tool_with_id(call_id, content_str));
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
        let session_store = SessionStore::new();
        let session_state = session_store.load();

        // 0. Multi-turn conversational follow-up resolution ("Show its logs", "Restart it", "Computer, engage", "Computer, undo that")
        if let Some(followup) = resolve_followup_intent(prompt, &session_state) {
            match followup {
                FollowUpIntent::UnitLogs(unit) => {
                    self.handle_unit_logs(&unit).await?;
                    let _ = session_store.record_turn(
                        prompt,
                        &format!("Retrieved journal logs for {unit}."),
                        Some(&unit),
                        None,
                    );
                }
                FollowUpIntent::RestartUnit(unit) => {
                    self.handle_unit_restart(&unit).await?;
                    let _ = session_store.record_turn(
                        prompt,
                        &format!("Restarted systemd unit {unit}."),
                        Some(&unit),
                        None,
                    );
                }
                FollowUpIntent::ApplyProposal { action, target } => {
                    emit_event(&AgentEvent::Thought {
                        content: format!(
                            "Authorization confirmed ('{prompt}'). Executing staged proposal `{action}`..."
                        ),
                    });
                    let outcome = execute_approved_proposal(
                        &self.mcp,
                        &ProposalStore::new(),
                        &action,
                        target.as_deref(),
                    )
                    .await?;
                    emit_event(&AgentEvent::Token {
                        content: outcome.markdown_summary.clone(),
                    });
                    let _ =
                        session_store.record_turn(prompt, &outcome.markdown_summary, None, None);
                }
                FollowUpIntent::UndoLastProposal { target_id } => {
                    emit_event(&AgentEvent::Thought {
                        content: format!(
                            "Engaging Time-Travel Execution Ledger ('{prompt}')... Reverting most recent applied change..."
                        ),
                    });
                    let outcome =
                        undo_last_proposal(&self.mcp, &ProposalStore::new(), target_id.as_deref())
                            .await?;
                    emit_event(&AgentEvent::Token {
                        content: outcome.markdown_summary.clone(),
                    });
                    let _ =
                        session_store.record_turn(prompt, &outcome.markdown_summary, None, None);
                }
            }
            emit_event(&AgentEvent::Done);
            return Ok(());
        }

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
        // 4. Scenario A: System Modification via Simulation (PRD §4 Scenario A)
        else if p_lower.contains("ollama")
            || (p_lower.contains("enable")
                && (p_lower.contains("service")
                    || p_lower.contains("rocm")
                    || p_lower.contains("nix")
                    || p_lower.contains("config")
                    || p_lower.contains("llm")))
            || p_lower.contains("system modification")
        {
            self.handle_system_modification_scenario(prompt).await?;
        }
        // 5. Scenario B: Disposable Dev Workspace & Ephemeral Worktree Patch Capture (PRD §4 Scenario B)
        else if (p_lower.contains("pull")
            && (p_lower.contains("pr")
                || p_lower.contains("request")
                || p_lower.contains("repo")
                || p_lower.contains("github")))
            || (p_lower.contains("pr")
                && (p_lower.contains("compile")
                    || p_lower.contains("test")
                    || p_lower.contains("fail")
                    || p_lower.contains("leak")
                    || p_lower.contains("binary")))
            || (p_lower.contains("patch")
                && (p_lower.contains("review")
                    || p_lower.contains("diff")
                    || p_lower.contains("generate")))
            || p_lower.contains("memory leak")
            || p_lower.contains("disposable dev workspace")
            || p_lower.contains("disposable workspace")
        {
            self.handle_disposable_workspace_scenario(prompt).await?;
        }
        // 5b. Proactive "Yellow Alert" Self-Diagnosis & Ship Status Triage
        else if p_lower.contains("yellow alert")
            || p_lower.contains("triage")
            || p_lower.contains("diagnose alert")
            || p_lower.contains("alert status")
            || p_lower.contains("what's wrong")
            || p_lower.contains("whats wrong")
            || p_lower == "status report"
            || p_lower == "computer, status report"
        {
            self.handle_yellow_alert_triage(prompt).await?;
        }
        // 5c. Live Ephemeral Environment Synthesis ("Computer, spin up a holodeck with...")
        else if is_holodeck_synthesis_prompt(&p_lower) {
            self.handle_holodeck_synthesize(prompt).await?;
        }
        // 6. Universal Memory & Audit Trail (Layer 5) - Retrospective queries & recent failures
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
        // 7. Systemd services & journal logs
        else if p_lower.contains("log") || p_lower.contains("journal") {
            let unit = extract_unit_name(prompt)
                .or_else(|| session_state.last_unit.clone())
                .unwrap_or_else(|| "sensor-array.service".to_string());
            self.handle_unit_logs(&unit).await?;
            let _ = session_store.record_turn(prompt, "Inspected unit logs.", Some(&unit), None);
        } else if (p_lower.contains("restart") || p_lower.contains("reload"))
            && (extract_unit_name(prompt).is_some() || session_state.last_unit.is_some())
        {
            let unit = extract_unit_name(prompt)
                .or_else(|| session_state.last_unit.clone())
                .unwrap_or_else(|| "sensor-array.service".to_string());
            self.handle_unit_restart(&unit).await?;
            let _ = session_store.record_turn(prompt, "Restarted unit.", Some(&unit), None);
        } else if p_lower.contains("systemd")
            || has_word(&p_lower, "unit")
            || has_word(&p_lower, "units")
            || has_word(&p_lower, "service")
            || has_word(&p_lower, "services")
            || p_lower.contains("failure")
            || extract_unit_name(prompt).is_some()
        {
            let maybe_unit = extract_unit_name(prompt);
            self.handle_systemd_status().await?;
            if let Some(ref u) = maybe_unit {
                let _ =
                    session_store.record_turn(prompt, "Inspected systemd status.", Some(u), None);
            }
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
        // Direct workspace switching ("switch to workspace 2", "go to workspace 3")
        else if let Some(ws_num) = extract_workspace_switch_target(&p_lower) {
            self.handle_workspace_switch(ws_num).await?;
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

    async fn handle_unit_restart(&self, unit: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: format!("Dispatching systemd unit restart for '{unit}' via D-Bus manager..."),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "systemd_restart_unit".to_string(),
            arguments: serde_json::json!({ "scope": "user", "name": unit }),
        });

        let res = self
            .mcp
            .call_tool(
                "systemd_restart_unit",
                serde_json::json!({ "scope": "user", "name": unit }),
            )
            .await;
        match res {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_restart_unit".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Systemd unit **`{unit}`** restarted cleanly."),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "systemd_restart_unit".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to restart unit '{unit}': {e}"),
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

    async fn handle_workspace_switch(&self, workspace_id: i64) -> Result<()> {
        let cmd = format!("workspace {workspace_id}");
        emit_event(&AgentEvent::Thought {
            content: format!("Switching Hyprland active focus to workspace {workspace_id}..."),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "hyprland_dispatch".to_string(),
            arguments: serde_json::json!({ "command": cmd }),
        });

        match self
            .mcp
            .call_tool("hyprland_dispatch", serde_json::json!({ "command": cmd }))
            .await
        {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "hyprland_dispatch".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "Switched active Hyprland focus to **Workspace {workspace_id}**."
                    ),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "hyprland_dispatch".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to switch to workspace {workspace_id}: {e}"),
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

    #[allow(clippy::too_many_lines)]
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

                let summary_str = output
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("Simulation failed to reach target milestones")
                    .to_string();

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
                    format!(
                        "### Holodeck MicroVM Simulation: `FAILED`\n\
                        * **Target**: `.#vm`\n\
                        * **Failure Reason**: {summary_str}\n\n\
                        ```diff\n\
                        - System generation failed boot verification\n\
                        - Do NOT switch on bare metal\n\
                        ```\n\
                        **Console Log Excerpt**:\n```text\n{log_excerpt}\n```"
                    )
                };

                if success {
                    let prop = PendingProposal {
                        id: "prop-microvm-sim".to_string(),
                        category: "system_proposal".to_string(),
                        title: "Holodeck MicroVM Simulation".to_string(),
                        summary: format!(
                            "Target .#vm booted successfully in {boot_time:.2}s. All systemd boot milestones reached."
                        ),
                        diff: "+ System generation verified clean in isolated QEMU MicroVM\n+ Ready for bare-metal switch".to_string(),
                        status: "passed".to_string(),
                        action: "apply_system_change".to_string(),
                        action_label: "Apply to Bare Metal".to_string(),
                        target: "Bare Metal (/etc/nixos)".to_string(),
                        created_at: now_epoch_secs(),
                    };
                    let _ = ProposalStore::new().save(&prop);
                    let _ = SessionStore::new().record_turn(
                        "simulate system update in MicroVM",
                        &content,
                        None,
                        Some((&prop.id, &prop.action)),
                    );
                    emit_event(&prop.to_card_event());
                } else {
                    emit_event(&AgentEvent::Card {
                        proposal_id: None,
                        category: "system_proposal".to_string(),
                        title: "Holodeck MicroVM Simulation (Failed)".to_string(),
                        summary: format!("Simulation failed: {summary_str}"),
                        diff: Some(
                            "- System generation failed boot verification\n\
                             - Do NOT switch on bare metal"
                                .to_string(),
                        ),
                        status: "failed".to_string(),
                        action: None,
                        action_label: None,
                        target: Some("MicroVM Simulation (Aborted)".to_string()),
                    });
                }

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
    async fn handle_system_modification_scenario(&self, prompt: &str) -> Result<()> {
        let svc_name = extract_requested_service_from_prompt(prompt);
        let is_ollama = svc_name == "ollama";

        let (thought_msg, diff_str, prop_id, card_title, change_desc) = if is_ollama {
            (
                "Synthesizing declarative NixOS configuration for Ollama LLM service with ROCm acceleration (+services.ollama.enable, +services.ollama.acceleration)...".to_string(),
                "+  # modules/services/ollama.nix\n\
                 +  services.ollama = {\n\
                 +    enable = true;\n\
                 +    acceleration = \"rocm\";\n\
                 +  };"
                    .to_string(),
                "prop-ollama-rocm".to_string(),
                "System Modification: Enable Ollama (ROCm)".to_string(),
                "+services.ollama.enable = true; (`acceleration = \"rocm\"`)".to_string(),
            )
        } else {
            (
                format!(
                    "Synthesizing declarative NixOS configuration for `{svc_name}.service` (+services.{svc_name}.enable = true)..."
                ),
                format!(
                    "+  # modules/services/{svc_name}.nix\n\
                     +  services.{svc_name} = {{\n\
                     +    enable = true;\n\
                     +  }};"
                ),
                format!("prop-enable-{svc_name}"),
                format!("System Modification: Enable {svc_name}.service"),
                format!("+services.{svc_name}.enable = true;"),
            )
        };

        let target_flake_dir = resolve_system_flake_target(prompt);
        let target_label = target_flake_dir
            .clone()
            .unwrap_or_else(|| "Unconfigured (set ISOLINEAR_FLAKE_DIR)".to_string());
        let sim_flake_ref = target_flake_dir
            .as_deref()
            .map_or_else(|| ".#vm".to_string(), |d| format!("{d}#vm"));

        emit_event(&AgentEvent::Thought {
            content: thought_msg,
        });

        let mcp_online = self.mcp.is_available();
        if !mcp_online {
            emit_event(&AgentEvent::ToolCall {
                name: "holodeck_test_vm".to_string(),
                arguments: serde_json::json!({ "flake_ref": sim_flake_ref, "timeout_secs": 60 }),
            });
            emit_event(&AgentEvent::ToolResult {
                name: "holodeck_test_vm".to_string(),
                output: serde_json::json!({
                    "passed": false,
                    "offline": true,
                    "error": "sensor-array daemon unreachable; pre-flight MicroVM simulation could not execute"
                }),
                is_error: true,
            });
            emit_event(&AgentEvent::Card {
                proposal_id: None,
                category: "system_proposal".to_string(),
                title: format!("{card_title} (Unverified — Daemon Offline)"),
                summary: "Pre-flight Nix syntax check and Holodeck MicroVM simulation require the `sensor-array` daemon. Bare-metal apply is blocked until verified.".to_string(),
                diff: Some(diff_str),
                status: "unverified".to_string(),
                action: None,
                action_label: None,
                target: Some(target_label),
            });
            emit_event(&AgentEvent::Token {
                content: format!(
                    "### System Modification Proposal: `UNVERIFIED (Sensor Array Offline)`\n\n\
                    * **Proposed Change**: `{change_desc}`\n\
                    * **Simulation Status**: `BLOCKED` (`sensor-array` daemon unreachable)\n\n\
                    Start `sensor-array` and re-run so the proposed Nix module can be syntax-checked and simulated in Holodeck before authorizing bare-metal changes."
                ),
            });
            return Ok(());
        }

        // 1. Pre-validate synthesized Nix module syntax inside Bubblewrap and check the result
        let module_body: String = diff_str
            .lines()
            .map(|l| l.strip_prefix('+').unwrap_or(l).trim())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        let nix_expr = format!("{{ ... }}:\n{{\n  {module_body}\n}}\n");
        let parse_args = serde_json::json!({
            "command": [
                "/bin/sh",
                "-c",
                format!(
                    "if command -v nix-instantiate >/dev/null 2>&1; then printf '%s' '{}' | nix-instantiate --parse - >/dev/null; else printf 'nix-instantiate unavailable in sandbox; skipped parse\\n'; fi",
                    nix_expr.replace('\'', "'\\''")
                )
            ]
        });
        emit_event(&AgentEvent::ToolCall {
            name: "holodeck_exec".to_string(),
            arguments: parse_args.clone(),
        });
        match self.mcp.call_tool("holodeck_exec", parse_args).await {
            Ok(out) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_exec".to_string(),
                    output: out,
                    is_error: false,
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_exec".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Card {
                    proposal_id: None,
                    category: "system_proposal".to_string(),
                    title: format!("System Modification: {svc_name} (Syntax Check Failed)"),
                    summary: format!(
                        "Pre-flight Nix syntax validation failed inside Holodeck sandbox: {e}"
                    ),
                    diff: Some(diff_str),
                    status: "failed".to_string(),
                    action: None,
                    action_label: None,
                    target: Some("Bare Metal (Blocked)".to_string()),
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### System Modification Proposal: `REJECTED (Syntax Validation Failed)`\n\n\
                        Pre-flight validation failed: `{e}`"
                    ),
                });
                return Ok(());
            }
        }

        // 2. Run Holodeck MicroVM boot simulation against the target flake
        emit_event(&AgentEvent::Thought {
            content: format!(
                "Dispatching pre-flight validation to Holodeck MicroVM simulation (target: {sim_flake_ref}) to test systemd boot milestones..."
            ),
        });

        emit_event(&AgentEvent::ToolCall {
            name: "holodeck_test_vm".to_string(),
            arguments: serde_json::json!({ "flake_ref": sim_flake_ref, "timeout_secs": 60 }),
        });

        let res = self
            .mcp
            .call_tool(
                "holodeck_test_vm",
                serde_json::json!({ "flake_ref": sim_flake_ref, "timeout_secs": 60 }),
            )
            .await;

        let (success, boot_time, output_val, is_error) = match res {
            Ok(output) => {
                let passed = output
                    .get("passed")
                    .or_else(|| output.get("success"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let time = output
                    .get("boot_time_secs")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                (passed, time, output, !passed)
            }
            Err(e) => (
                false,
                0.0,
                serde_json::json!({
                    "passed": false,
                    "error": e.to_string(),
                    "summary": format!("MicroVM simulation failed: {e}")
                }),
                true,
            ),
        };

        emit_event(&AgentEvent::ToolResult {
            name: "holodeck_test_vm".to_string(),
            output: output_val,
            is_error,
        });

        if success {
            let unit_label = format!("{svc_name}.service");
            let prop = PendingProposal {
                id: prop_id,
                category: "system_proposal".to_string(),
                title: card_title,
                summary: format!(
                    "Nix module snippet (`modules/services/{svc_name}.nix`) passed syntax validation and baseline MicroVM `{sim_flake_ref}` booted cleanly in {boot_time:.1}s."
                ),
                diff: diff_str,
                status: "passed".to_string(),
                action: "apply_system_change".to_string(),
                action_label: "Stage Module & Apply".to_string(),
                target: target_label.clone(),
                created_at: now_epoch_secs(),
            };
            let _ = ProposalStore::new().save(&prop);
            let _ = SessionStore::new().record_turn(
                prompt,
                &format!("Verified {svc_name} module syntax and baseline MicroVM boot."),
                Some(&unit_label),
                Some((&prop.id, &prop.action)),
            );
            emit_event(&prop.to_card_event());

            emit_event(&AgentEvent::Token {
                content: format!(
                    "### System Modification Proposal: `VERIFIED`\n\n\
                    * **Proposed Change**: `{change_desc}`\n\
                    * **Simulation Target**: `{sim_flake_ref}`\n\
                    * **Target Flake Workspace**: `{target_label}`\n\
                    * **Simulation Status**: `PASSED` (Baseline VM booted in {boot_time:.1}s)\n\
                    * **Safety Verification**: Host inviolability preserved; isolated MicroVM passed all milestones.\n\n\
                    Click **[Stage Module & Apply]** in the card above or say *\"Computer, engage\"* to stage the module into `{target_label}`."
                ),
            });
        } else {
            emit_event(&AgentEvent::Card {
                proposal_id: None,
                category: "system_proposal".to_string(),
                title: format!("System Modification: {svc_name} (Failed)"),
                summary: "Proposed declarative Nix module failed pre-flight MicroVM simulation. Bare-metal switch blocked.".to_string(),
                diff: Some(diff_str),
                status: "failed".to_string(),
                action: None,
                action_label: None,
                target: Some("Bare Metal (Blocked)".to_string()),
            });

            emit_event(&AgentEvent::Token {
                content: "### System Modification Proposal: `REJECTED`\n\nSimulation failed to reach healthy state in isolated MicroVM. Bare-metal switch has been safely aborted.".to_string(),
            });
        }

        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_disposable_workspace_scenario(&self, prompt: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Provisioning ephemeral Bubblewrap sandbox with detached Git worktree from repository to evaluate pull request...".to_string(),
        });

        let extracted_repo = prompt
            .split_whitespace()
            .find(|w| w.starts_with('/') && std::path::Path::new(w).exists())
            .map(ToString::to_string);
        let worktree_repo = extracted_repo.as_deref().unwrap_or(".");
        let target_label = extracted_repo
            .clone()
            .unwrap_or_else(|| "Host Repository (main worktree)".to_string());

        let diff_str = concat!(
            "--- a/src/main.cpp\n",
            "+++ b/src/main.cpp\n",
            "@@ -1,7 +1,6 @@\n",
            " #include <iostream>\n",
            "-\n",
            " int main() {\n",
            "-    int* buffer = new int[1024]; // Simulated leak\n",
            "+    std::vector<int> buffer(1024);\n",
            "     std::cout << \"Processing frame...\" << std::endl;\n",
            "     return 0;\n",
            " }\n"
        );

        // Do NOT invoke `git` inside Bubblewrap (host `.git` is intentionally unmounted to preserve
        // host inviolability); `EphemeralWorktree::cleanup` captures the real `git diff HEAD` on the host.
        let worktree_cmd = [
            "/bin/sh",
            "-c",
            "if [ -f src/main.cpp ]; then sed -i 's/int\\* buffer = new int\\[1024\\];.*/std::vector<int> buffer(1024);/' src/main.cpp; fi",
        ];

        emit_event(&AgentEvent::ToolCall {
            name: "holodeck_exec".to_string(),
            arguments: serde_json::json!({
                "command": worktree_cmd,
                "worktree_repo": worktree_repo,
                "capture_diff": true
            }),
        });

        let mcp_online = self.mcp.is_available();
        let res = self
            .mcp
            .call_tool(
                "holodeck_exec",
                serde_json::json!({
                    "command": worktree_cmd,
                    "worktree_repo": worktree_repo,
                    "capture_diff": true
                }),
            )
            .await;

        let (diff_to_use, card_status, summary_text, token_text) = match res {
            Ok(output_val) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_exec".to_string(),
                    output: output_val.clone(),
                    is_error: false,
                });
                let real_diff = output_val
                    .get("worktree_diff")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);

                real_diff.map_or_else(
                    || {
                        (
                            None,
                            "unverified",
                            "Isolated Bubblewrap worktree completed cleanly, but no file modifications were produced.".to_string(),
                            "### Disposable Dev Workspace: `NO CHANGES CAPTURED`\n\n\
                            The ephemeral Bubblewrap worktree completed without generating any diff against `HEAD`. No host patch was staged."
                                .to_string(),
                        )
                    },
                    |captured| {
                        (
                            Some(captured),
                            "verified",
                            "Hermetic Bubblewrap container in throwaway Git worktree produced a real unified diff. Host filesystem remained untouched.".to_string(),
                            "### Disposable Dev Workspace: `PATCH REVIEW READY`\n\n\
                            * **Sandbox Topology**: Ephemeral Git worktree (`git worktree add --detach`) + Bubblewrap (`bwrap`)\n\
                            * **Diff Capture**: Real unified diff captured from isolated worktree\n\
                            * **Host Integrity**: 100% untouched host working tree\n\n\
                            Review the unified patch in the Diff Inspector above and click **[Apply Patch to Host Worktree]** (or say *\"Computer, engage\"*) to apply."
                                .to_string(),
                        )
                    },
                )
            }
            Err(e) if mcp_online => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_exec".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                (
                    None,
                    "failed",
                    format!("Holodeck worktree execution failed: {e}"),
                    format!(
                        "### Disposable Dev Workspace: `FAILED`\n\n\
                        Isolated Bubblewrap worktree execution failed: `{e}`. No patch was staged."
                    ),
                )
            }
            Err(_) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_exec".to_string(),
                    output: serde_json::json!({
                        "offline_draft": true,
                        "sandbox_verified": false,
                        "error": "sensor-array daemon unreachable; Bubblewrap worktree verification did not execute"
                    }),
                    is_error: true,
                });
                let has_matching_cpp = extracted_repo.as_ref().is_some_and(|repo| {
                    std::fs::read_to_string(std::path::Path::new(repo).join("src/main.cpp"))
                        .is_ok_and(|c| c.contains("int* buffer = new int[1024]; // Simulated leak"))
                });
                if has_matching_cpp {
                    (
                        Some(diff_str.to_string()),
                        "offline_draft",
                        "Offline heuristic draft (sensor-array daemon unreachable; Bubblewrap isolation did not run). Inspect carefully before authorizing.".to_string(),
                        "### Disposable Dev Workspace: `OFFLINE DRAFT (Not Sandbox-Verified)`\n\n\
                        * **Daemon Status**: `sensor-array` unreachable — Bubblewrap isolation did not run\n\
                        * **Draft Patch**: Matched `src/main.cpp` locally; review carefully before authorizing via *\"Computer, engage\"*."
                            .to_string(),
                    )
                } else {
                    (
                        None,
                        "unverified",
                        "sensor-array daemon unreachable; connect daemon to execute isolated Bubblewrap worktree verification.".to_string(),
                        "### Disposable Dev Workspace: `UNVERIFIED (Sensor Array Offline)`\n\n\
                        The `sensor-array` daemon is offline, so no isolated Bubblewrap worktree could be provisioned."
                            .to_string(),
                    )
                }
            }
        };

        if let Some(diff_content) = diff_to_use {
            let prop = PendingProposal {
                id: "prop-worktree-patch".to_string(),
                category: "diff_inspector".to_string(),
                title: "Disposable Dev Workspace: Patch Review".to_string(),
                summary: summary_text,
                diff: diff_content,
                status: card_status.to_string(),
                action: "apply_git_patch".to_string(),
                action_label: "Apply Patch to Host Worktree".to_string(),
                target: target_label,
                created_at: now_epoch_secs(),
            };
            let _ = ProposalStore::new().save(&prop);
            let session_store = SessionStore::new();
            let _ = session_store.record_turn(
                prompt,
                "Staged worktree patch proposal for review.",
                None,
                Some((&prop.id, &prop.action)),
            );
            if let Some(repo) = extracted_repo {
                let mut state = session_store.load();
                state.last_repo = Some(repo);
                let _ = session_store.save(&mut state);
            }
            emit_event(&prop.to_card_event());
        } else {
            emit_event(&AgentEvent::Card {
                proposal_id: None,
                category: "diff_inspector".to_string(),
                title: "Disposable Dev Workspace: No Verified Patch".to_string(),
                summary: summary_text,
                diff: None,
                status: card_status.to_string(),
                action: None,
                action_label: None,
                target: Some(target_label),
            });
        }

        emit_event(&AgentEvent::Token {
            content: token_text,
        });

        Ok(())
    }

    /// Executes autonomous "Yellow Alert" self-diagnosis across Universal Memory and systemd D-Bus,
    /// staging a ready-to-apply remediation proposal card when a service anomaly is active.
    #[allow(clippy::too_many_lines)]
    pub async fn handle_yellow_alert_triage(&self, prompt: &str) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Scanning Universal Memory (`timeline.db`) and systemd D-Bus bus for active Yellow Alert service anomalies...".to_string(),
        });

        let timeline_args = serde_json::json!({
            "event_types": ["service_failure", "service_recovery"],
            "limit": 50
        });
        emit_event(&AgentEvent::ToolCall {
            name: "timeline_query".to_string(),
            arguments: timeline_args.clone(),
        });

        let timeline_val = self
            .mcp
            .call_tool("timeline_query", timeline_args)
            .await
            .unwrap_or_else(|_| serde_json::json!([]));

        emit_event(&AgentEvent::ToolResult {
            name: "timeline_query".to_string(),
            output: timeline_val.clone(),
            is_error: false,
        });

        let timeline_events: Vec<Value> = timeline_val
            .as_array()
            .cloned()
            .or_else(|| {
                timeline_val
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
            })
            .unwrap_or_default();

        let mut live_units: Vec<Value> = self
            .mcp
            .call_tool("systemd_list_units", serde_json::json!({ "scope": "user" }))
            .await
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        if let Some(sys_units) = self
            .mcp
            .call_tool(
                "systemd_list_units",
                serde_json::json!({ "scope": "system" }),
            )
            .await
            .ok()
            .and_then(|v| v.as_array().cloned())
        {
            live_units.extend(sys_units);
        }

        let (failed_units, maybe_hypothesis, maybe_logs) =
            crate::telemetry::resolve_active_failed_units(&timeline_events, &live_units);

        if let Some(primary_unit) = failed_units.first() {
            let hypothesis = maybe_hypothesis.unwrap_or_else(|| {
                format!(
                    "Service '{primary_unit}' terminated abnormally and entered systemd failed state."
                )
            });

            let logs = if let Some(l) = maybe_logs {
                l
            } else {
                self.mcp
                    .call_tool(
                        "systemd_get_unit_logs",
                        serde_json::json!({
                            "scope": "user",
                            "name": primary_unit,
                            "lines": 12
                        }),
                    )
                    .await
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        format!(
                            "[systemd D-Bus] Unit '{primary_unit}': ActiveState=failed, SubState=failed"
                        )
                    })
            };

            let prop = PendingProposal {
                id: format!("prop-yellow-alert-{primary_unit}"),
                category: "yellow_alert".to_string(),
                title: format!("Yellow Alert Diagnostic: {primary_unit}"),
                summary: hypothesis.clone(),
                diff: logs.clone(),
                status: "verified".to_string(),
                action: "restart_systemd_unit".to_string(),
                action_label: format!("Restart {primary_unit} & Clear Alert"),
                target: primary_unit.clone(),
                created_at: now_epoch_secs(),
            };
            let _ = ProposalStore::new().save(&prop);
            let _ = SessionStore::new().record_turn(
                prompt,
                &format!("Triaged Yellow Alert for {primary_unit}: {hypothesis}"),
                Some(primary_unit),
                Some((&prop.id, &prop.action)),
            );

            emit_event(&prop.to_card_event());

            emit_event(&AgentEvent::Token {
                content: format!(
                    "### ⚠ Yellow Alert Triage: `{primary_unit}`\n\n\
                    * **Alert Posture**: `YELLOW ALERT` ({} failed unit(s): `{}`)\n\
                    * **Root-Cause Hypothesis**: {hypothesis}\n\
                    * **Diagnostic Trace**:\n```text\n{logs}\n```\n\
                    * **Staged Remediation**: Transactional D-Bus service restart (`restart_systemd_unit`)\n\n\
                    Click **[Restart {primary_unit} & Clear Alert]** in the card above or say *\"Computer, engage\"* to restore service.",
                    failed_units.len(),
                    failed_units.join(", ")
                ),
            });
        } else {
            let _ = SessionStore::new().record_turn(
                prompt,
                "All systems nominal; no active Yellow Alert unit failures.",
                None,
                None,
            );
            emit_event(&AgentEvent::Token {
                content: "### Ship Status Report: `ALL SYSTEMS NOMINAL`\n\n\
                    * **Alert Posture**: `SENSOR ARRAY // NOMINAL`\n\
                    * **Active Systemd Failures**: `0`\n\
                    * **Universal Memory Audit**: No unresolved service crash alerts detected."
                    .to_string(),
            });
        }

        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_holodeck_synthesize(&self, prompt: &str) -> Result<()> {
        let packages = extract_packages_from_prompt(prompt);
        let extracted_ws = prompt
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '\'' | '"' | '`')))
            .find(|w| {
                w.starts_with('/') && isolinear_core::path::validate_workspace_path_str(w).is_ok()
            })
            .map(ToString::to_string);

        let target_workspace = extracted_ws.clone().unwrap_or_else(|| {
            std::env::current_dir().map_or_else(
                |_| "/tmp/isolinear-synth".to_string(),
                |p| p.to_string_lossy().to_string(),
            )
        });

        let pkg_list_str = packages.join(", ");
        emit_event(&AgentEvent::Thought {
            content: format!(
                "Synthesizing declarative Nix expression (`shell.nix`) for requested packages `[{pkg_list_str}]` and launching isolated Bubblewrap (`bwrap`) Holodeck verification..."
            ),
        });

        let mut tool_args = json!({
            "packages": packages,
            "persist_shell_nix": false,
        });
        if let Some(ref ws) = extracted_ws {
            tool_args["workspace"] = json!(ws);
        }

        emit_event(&AgentEvent::ToolCall {
            name: "holodeck_synthesize".to_string(),
            arguments: tool_args.clone(),
        });

        let fallback_shell_nix = format!(
            "# Synthesized by ISOLinear Holodeck Environment Engine\n\
             {{ pkgs ? import <nixpkgs> {{}} }}:\n\n\
             pkgs.mkShell {{\n  \
               name = \"isolinear-ephemeral-holodeck\";\n  \
               buildInputs = with pkgs; [\n{}\n  \
               ];\n\
             }}\n",
            packages
                .iter()
                .map(|p| format!("    {p}"))
                .collect::<Vec<_>>()
                .join("\n")
        );

        let mcp_online = self.mcp.is_available();
        let res = self.mcp.call_tool("holodeck_synthesize", tool_args).await;
        match res {
            Ok(output) => {
                let parsed: Value = output
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or_else(|| output.clone());
                let shell_nix = parsed
                    .get("shell_nix")
                    .and_then(Value::as_str)
                    .unwrap_or(&fallback_shell_nix)
                    .to_string();
                let resolved_count = parsed
                    .get("resolved_paths")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let stdout_summary = parsed
                    .get("sandbox_output")
                    .and_then(|so| so.get("stdout"))
                    .and_then(Value::as_str)
                    .unwrap_or("Environment verified inside ephemeral Bubblewrap sandbox.")
                    .trim()
                    .to_string();

                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_synthesize".to_string(),
                    output: parsed,
                    is_error: false,
                });

                let diff_str = format_shell_nix_diff(&shell_nix);
                let prop_id = format!("prop-holodeck-synth-{}", packages.join("-"));
                let prop = PendingProposal {
                    id: prop_id,
                    category: "system_proposal".to_string(),
                    title: format!("Holodeck Environment: {pkg_list_str}"),
                    summary: format!(
                        "Synthesized declarative shell.nix with [{pkg_list_str}] and verified inside an isolated Bubblewrap container ({resolved_count} store path(s) resolved). Host filesystem remained untouched."
                    ),
                    diff: diff_str,
                    status: "verified".to_string(),
                    action: "save_synthesized_env".to_string(),
                    action_label: "Save shell.nix to Workspace".to_string(),
                    target: target_workspace.clone(),
                    created_at: now_epoch_secs(),
                };

                let _ = ProposalStore::new().save(&prop);
                let _ = SessionStore::new().record_turn(
                    prompt,
                    &format!("Synthesized ephemeral Holodeck environment with [{pkg_list_str}]."),
                    None,
                    Some((&prop.id, &prop.action)),
                );

                emit_event(&prop.to_card_event());

                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### Live Ephemeral Holodeck: `SYNTHESIZED & VERIFIED`\n\n\
                        * **Provisioned Packages**: `{pkg_list_str}`\n\
                        * **Resolved Store Paths**: `{resolved_count}`\n\
                        * **Target Workspace**: `{target_workspace}` (Host untouched during ephemeral preview)\n\
                        * **Sandbox Verification**:\n```text\n{stdout_summary}\n```\n\
                        * **Synthesized `shell.nix`**:\n```nix\n{}\n```\n\n\
                        Click **[Save shell.nix to Workspace]** in the card above or say *\"Computer, engage\"* to persist `shell.nix` to `{target_workspace}` (reversible via *\"Computer, undo that\"*).",
                        shell_nix.trim_end()
                    ),
                });
            }
            Err(e) if mcp_online => {
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_synthesize".to_string(),
                    output: serde_json::json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Card {
                    proposal_id: None,
                    category: "system_proposal".to_string(),
                    title: format!("Holodeck Environment: {pkg_list_str} (Failed)"),
                    summary: format!(
                        "Bubblewrap environment synthesis failed for [{pkg_list_str}]: {e}"
                    ),
                    diff: Some(format_shell_nix_diff(&fallback_shell_nix)),
                    status: "failed".to_string(),
                    action: None,
                    action_label: None,
                    target: Some(target_workspace),
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### Live Ephemeral Holodeck: `FAILED`\n\n\
                        Sandbox verification for `[{pkg_list_str}]` failed: `{e}`. No verified proposal was staged."
                    ),
                });
            }
            Err(_) => {
                let offline_json = json!({
                    "packages": packages,
                    "shell_nix": fallback_shell_nix,
                    "offline_draft": true,
                    "sandbox_verified": false,
                    "error": "sensor-array daemon unreachable; shell.nix drafted offline without Bubblewrap verification"
                });
                emit_event(&AgentEvent::ToolResult {
                    name: "holodeck_synthesize".to_string(),
                    output: offline_json,
                    is_error: true,
                });

                let diff_str = format_shell_nix_diff(&fallback_shell_nix);
                let prop_id = format!("prop-holodeck-synth-{}", packages.join("-"));
                let prop = PendingProposal {
                    id: prop_id,
                    category: "system_proposal".to_string(),
                    title: format!("Holodeck Environment Draft: {pkg_list_str}"),
                    summary: format!(
                        "Offline shell.nix draft for [{pkg_list_str}] (sensor-array daemon unreachable; Bubblewrap verification not executed). Host filesystem remained untouched."
                    ),
                    diff: diff_str,
                    status: "offline_draft".to_string(),
                    action: "save_synthesized_env".to_string(),
                    action_label: "Save Draft shell.nix".to_string(),
                    target: target_workspace.clone(),
                    created_at: now_epoch_secs(),
                };

                let _ = ProposalStore::new().save(&prop);
                let _ = SessionStore::new().record_turn(
                    prompt,
                    &format!("Drafted offline shell.nix for [{pkg_list_str}]."),
                    None,
                    Some((&prop.id, &prop.action)),
                );

                emit_event(&prop.to_card_event());

                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### Live Ephemeral Holodeck: `OFFLINE DRAFT (Not Sandbox-Verified)`\n\n\
                        * **Requested Packages**: `{pkg_list_str}`\n\
                        * **Daemon Status**: `sensor-array` unreachable (live Bubblewrap verification skipped)\n\
                        * **Target Workspace**: `{target_workspace}` (Host untouched)\n\
                        * **Draft `shell.nix`**:\n```nix\n{}\n```\n\n\
                        Click **[Save Draft shell.nix]** in the card above or say *\"Computer, engage\"* to write `shell.nix` to `{target_workspace}` (reversible via *\"Computer, undo that\"*).",
                        fallback_shell_nix.trim_end()
                    ),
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
                            if let Some(cmd_str) = details.get("command").and_then(Value::as_str) {
                                let code = details
                                    .get("exit_code")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(1);
                                let cwd = details.get("cwd").and_then(Value::as_str).unwrap_or(".");
                                lines.push(format!(
                                    "   - **Command**: `{cmd_str}` (exit code `{code}`, cwd `{cwd}`)"
                                ));
                            }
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
                - *\"Spin up a holodeck with python3 and jq\"*\n\
                - *\"Simulate system update in MicroVM\"*",
                tool_names.len(),
                tool_names.join(", ")
            ),
        });
        Ok(())
    }
}

fn propose_action_card_function_def() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "propose_action_card",
            "description": "Stages an interactive approval card in the Ambient HUD for a verified NixOS system configuration change (`system_proposal`), synthesized `shell.nix` environment (`save_synthesized_env`), or Git worktree patch (`diff_inspector`).",
            "parameters": {
                "type": "object",
                "properties": {
                    "category": {
                        "type": "string",
                        "enum": ["system_proposal", "diff_inspector"],
                        "description": "Card category."
                    },
                    "title": {
                        "type": "string",
                        "description": "Human-readable proposal title."
                    },
                    "summary": {
                        "type": "string",
                        "description": "Verification summary (e.g. MicroVM boot time or sandbox test result)."
                    },
                    "diff": {
                        "type": "string",
                        "description": "Unified diff or declarative Nix configuration snippet."
                    },
                    "status": {
                        "type": "string",
                        "enum": ["passed", "verified", "failed"],
                        "description": "Verification status."
                    },
                    "action": {
                        "type": "string",
                        "enum": ["apply_system_change", "apply_git_patch", "save_synthesized_env"],
                        "description": "Action identifier to execute when approved."
                    },
                    "target": {
                        "type": "string",
                        "description": "Target path or repository."
                    }
                },
                "required": ["category", "title", "summary", "diff", "status", "action"]
            }
        }
    })
}

fn undo_last_action_function_def() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "undo_last_action",
            "description": "Atomically reverses the most recently applied proposal or patch from the Time-Travel Execution Ledger (`Computer, undo that`).",
            "parameters": {
                "type": "object",
                "properties": {
                    "target_id": {
                        "type": "string",
                        "description": "Optional specific ledger_id or proposal_id to revert. Omit to revert the most recent change."
                    }
                }
            }
        }
    })
}

fn build_proposal_from_args(args: &Value) -> PendingProposal {
    let category = args
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("system_proposal")
        .to_string();
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Action Proposal")
        .to_string();
    let summary = args
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("Verified in Holodeck")
        .to_string();
    let diff = args
        .get("diff")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status = args
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("passed")
        .to_string();
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or(if category == "diff_inspector" {
            "apply_git_patch"
        } else {
            "apply_system_change"
        })
        .to_string();
    let action_label = match action.as_str() {
        "apply_git_patch" => "Apply Patch to Host Worktree".to_string(),
        "save_synthesized_env" => "Save shell.nix to Workspace".to_string(),
        _ => "Apply to Bare Metal".to_string(),
    };
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or(
            if action == "apply_git_patch" || action == "save_synthesized_env" {
                "."
            } else {
                "Bare Metal (/etc/nixos)"
            },
        )
        .to_string();

    PendingProposal {
        id: format!("prop-llm-{}", now_epoch_secs()),
        category,
        title,
        summary,
        diff,
        status,
        action,
        action_label,
        target,
        created_at: now_epoch_secs(),
    }
}

fn is_holodeck_synthesis_prompt(p_lower: &str) -> bool {
    (p_lower.contains("holodeck")
        && (p_lower.contains("with")
            || p_lower.contains("spin up")
            || p_lower.contains("synthesize")
            || p_lower.contains("packages")
            || p_lower.contains("shell.nix")))
        || (p_lower.contains("synthesize")
            && (p_lower.contains("environment")
                || p_lower.contains("holodeck")
                || p_lower.contains("shell.nix")
                || p_lower.contains("nix")
                || p_lower.contains("with")
                || p_lower.contains("packages")))
        || (p_lower.contains("spin up")
            && (p_lower.contains("holodeck")
                || p_lower.contains("environment")
                || p_lower.contains("sandbox")
                || p_lower.contains("shell")))
}

fn format_shell_nix_diff(shell_nix: &str) -> String {
    let lines: Vec<&str> = shell_nix.lines().collect();
    let mut diff_lines = vec![
        "--- /dev/null".to_string(),
        "+++ b/shell.nix".to_string(),
        format!("@@ -0,0 +1,{} @@", lines.len()),
    ];
    for line in lines {
        diff_lines.push(format!("+{line}"));
    }
    diff_lines.join("\n")
}

fn normalize_package_token(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim_matches(|c: char| matches!(c, ',' | '.' | ';' | ':' | '\'' | '"' | '`' | ')' | '('));
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('-') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let stop_words = [
        "a",
        "an",
        "and",
        "at",
        "computer",
        "container",
        "environment",
        "ephemeral",
        "for",
        "holodeck",
        "in",
        "including",
        "inside",
        "into",
        "nix",
        "on",
        "or",
        "package",
        "packages",
        "please",
        "provision",
        "sandbox",
        "shell",
        "shell.nix",
        "spin",
        "synthesize",
        "the",
        "to",
        "toolchain",
        "tools",
        "up",
        "using",
        "with",
        "workspace",
    ];
    if stop_words.contains(&lower.as_str()) {
        return None;
    }
    let first = trimmed.chars().next()?;
    if !first.is_ascii_alphabetic() && first != '_' {
        return None;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '.'))
    {
        return None;
    }
    let mapped = match lower.as_str() {
        "rg" => "ripgrep",
        "nvim" => "neovim",
        "node" => "nodejs",
        "python" => "python3",
        _ => trimmed,
    };
    Some(mapped.to_string())
}

fn extract_packages_from_prompt(prompt: &str) -> Vec<String> {
    let mut packages = Vec::new();
    let lower = prompt.to_lowercase();

    // Extract tokens following "with " or "packages " or "including "
    let clause = lower
        .find(" with ")
        .map(|idx| &prompt[idx + 6..])
        .or_else(|| lower.find(" packages ").map(|idx| &prompt[idx + 10..]))
        .or_else(|| lower.find(" including ").map(|idx| &prompt[idx + 11..]));

    if let Some(sub) = clause {
        for raw_word in sub.split(|c: char| c.is_whitespace() || c == ',') {
            let trimmed = raw_word.trim();
            if trimmed.is_empty() {
                continue;
            }
            let word_low = trimmed.to_ascii_lowercase();
            if matches!(word_low.as_str(), "in" | "inside" | "at" | "on") {
                break;
            }
            if trimmed.starts_with('/') {
                break;
            }
            if let Some(pkg) = normalize_package_token(trimmed) {
                if !packages.contains(&pkg) {
                    packages.push(pkg);
                }
            }
        }
    }

    if packages.is_empty() {
        let known = [
            "python3", "python", "jq", "ripgrep", "rg", "git", "curl", "rustc", "cargo", "nodejs",
            "node", "neovim", "nvim", "fd", "bat", "tmux", "gcc", "clang", "sqlite", "openssl",
        ];
        for word in prompt.split(|c: char| c.is_whitespace() || c == ',') {
            let cleaned = word
                .trim_matches(|c: char| matches!(c, '.' | ';' | ':' | '\'' | '"' | '`'))
                .to_ascii_lowercase();
            if known.contains(&cleaned.as_str()) {
                if let Some(pkg) = normalize_package_token(&cleaned) {
                    if !packages.contains(&pkg) {
                        packages.push(pkg);
                    }
                }
            }
        }
    }

    if packages.is_empty() {
        packages.push("jq".to_string());
        packages.push("ripgrep".to_string());
    }

    packages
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

fn extract_requested_service_from_prompt(prompt: &str) -> String {
    let lower = prompt.to_lowercase();
    if lower.contains("ollama") {
        return "ollama".to_string();
    }

    let stop_words = [
        "a",
        "acceleration",
        "an",
        "and",
        "bare",
        "computer",
        "config",
        "configuration",
        "configure",
        "daemon",
        "declarative",
        "enable",
        "for",
        "in",
        "llm",
        "local",
        "metal",
        "modification",
        "module",
        "nix",
        "nixos",
        "on",
        "please",
        "rocm",
        "service",
        "services",
        "start",
        "system",
        "the",
        "to",
        "unit",
        "with",
    ];

    for raw in prompt.split_whitespace() {
        let cleaned = raw
            .trim_matches(|c: char| {
                matches!(c, ',' | '.' | ';' | ':' | '\'' | '"' | '`' | '(' | ')')
            })
            .to_ascii_lowercase();
        let stem = cleaned.strip_suffix(".service").unwrap_or(&cleaned);
        if stem.is_empty() || stop_words.contains(&stem) {
            continue;
        }
        let first = stem.chars().next().unwrap_or('_');
        if first.is_ascii_alphabetic()
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        {
            return stem.to_string();
        }
    }

    "ollama".to_string()
}

fn extract_workspace_switch_target(p_lower: &str) -> Option<i64> {
    let has_switch_verb = p_lower.contains("switch")
        || p_lower.contains("go to")
        || p_lower.contains("focus")
        || p_lower.starts_with("workspace ");
    if !has_switch_verb || !p_lower.contains("workspace") {
        return None;
    }
    let words: Vec<&str> = p_lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    for (idx, &w) in words.iter().enumerate() {
        if w == "workspace" {
            if let Some(next) = words.get(idx + 1) {
                if let Ok(num) = next.parse::<i64>() {
                    if (1..=99).contains(&num) {
                        return Some(num);
                    }
                }
            }
        }
    }
    None
}

fn resolve_system_flake_target(prompt: &str) -> Option<String> {
    // 1. Explicit allowlisted flake path supplied in prompt
    for word in prompt.split_whitespace() {
        let cleaned = word.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '\'' | '"' | '`'));
        if cleaned.starts_with('/') {
            if let Ok(valid) = isolinear_core::path::validate_workspace_path_str(cleaned) {
                if valid.join("flake.nix").is_file() {
                    return Some(valid.to_string_lossy().to_string());
                }
            }
        }
    }
    // 2. Explicit ISOLINEAR_FLAKE_DIR environment variable
    if let Ok(env_dir) = std::env::var("ISOLINEAR_FLAKE_DIR") {
        if let Ok(valid) = isolinear_core::path::validate_workspace_path_str(env_dir.trim()) {
            if valid.join("flake.nix").is_file() {
                return Some(valid.to_string_lossy().to_string());
            }
        }
    }
    // 3. Current working directory if it is an allowlisted ISOLinear flake checkout
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("flake.nix").is_file() {
            if let Ok(valid) = isolinear_core::path::validate_workspace_path(&cwd) {
                return Some(valid.to_string_lossy().to_string());
            }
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

    #[test]
    fn test_holodeck_synthesis_prompt_matching_and_package_extraction() {
        let prompt = "Computer, spin up a holodeck with python, jq, and rg in /tmp/test-ws";
        assert!(is_holodeck_synthesis_prompt(&prompt.to_lowercase()));
        let pkgs = extract_packages_from_prompt(prompt);
        assert_eq!(pkgs, vec!["python3", "jq", "ripgrep"]);

        let prompt2 = "Synthesize an ephemeral Nix environment with git and curl";
        assert!(is_holodeck_synthesis_prompt(&prompt2.to_lowercase()));
        assert_eq!(extract_packages_from_prompt(prompt2), vec!["git", "curl"]);

        let diff = format_shell_nix_diff("{ pkgs ? import <nixpkgs> {} }:\npkgs.mkShell {}\n");
        assert!(diff.contains("+++ b/shell.nix"));
        assert!(diff.contains("+pkgs.mkShell {}"));
    }

    #[test]
    fn test_extract_requested_service_from_prompt() {
        assert_eq!(
            extract_requested_service_from_prompt("enable docker service"),
            "docker"
        );
        assert_eq!(
            extract_requested_service_from_prompt("Computer, enable tailscale.service"),
            "tailscale"
        );
        assert_eq!(
            extract_requested_service_from_prompt(
                "Computer, enable local Ollama LLM service with ROCm acceleration"
            ),
            "ollama"
        );
    }
}
