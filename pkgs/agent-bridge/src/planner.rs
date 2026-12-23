//! Agent Execution Planner and Streamer for the Ambient HUD.

use crate::error::Result;
use crate::llm::{ChatMessage, LlmClient, LlmConfig, LlmTurnOutcome};
use crate::mcp_client::McpClient;
use crate::proposal::{
    execute_approved_proposal, now_epoch_secs, record_canvas_or_theme_ledger_entry,
    undo_last_proposal, PendingProposal, ProposalStore,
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

const DEFAULT_MAX_LLM_TURNS: usize = 20;

fn resolve_max_llm_turns() -> usize {
    std::env::var("ISOLINEAR_MAX_TURNS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .map_or(DEFAULT_MAX_LLM_TURNS, |n| n.clamp(1, 40))
}

/// Gathers a compact ambient context summary (recent Downloads + recent Universal Memory failures)
/// so the Ship's Computer has live situational awareness on every multi-turn session.
pub async fn build_ambient_context_summary(mcp: &McpClient) -> String {
    let mut sections = Vec::new();

    if let Some(home) = std::env::var_os("HOME") {
        let downloads = std::path::PathBuf::from(home).join("Downloads");
        if let Ok(entries) = std::fs::read_dir(&downloads) {
            let mut files: Vec<(u64, String)> = entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        return None;
                    }
                    let mtime = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs());
                    Some((mtime, name))
                })
                .collect();
            files.sort_by_key(|a| std::cmp::Reverse(a.0));
            let recent: Vec<String> = files.into_iter().take(5).map(|(_, n)| n).collect();
            if !recent.is_empty() {
                sections.push(format!("Recent ~/Downloads: {}", recent.join(", ")));
            }
        }
    }

    if mcp.is_available() {
        if let Ok(val) = mcp
            .call_tool(
                "timeline_query",
                json!({ "only_errors": true, "since_seconds_ago": 1800, "limit": 3 }),
            )
            .await
        {
            if let Some(arr) = val.as_array() {
                let mut err_items = Vec::new();
                for ev in arr {
                    let act = ev.get("action").and_then(Value::as_str).unwrap_or("error");
                    let diag = ev
                        .get("details")
                        .and_then(|d| {
                            d.get("stderr")
                                .or_else(|| d.get("error"))
                                .or_else(|| d.get("command"))
                        })
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if diag.is_empty() {
                        err_items.push(act.to_string());
                    } else {
                        let short: String = diag.chars().take(120).collect();
                        err_items.push(format!("{act} ({short})"));
                    }
                }
                if !err_items.is_empty() {
                    sections.push(format!(
                        "Recent 30m errors in timeline.db: {}",
                        err_items.join(" ; ")
                    ));
                }
            }
        }
    }

    sections.join("\n")
}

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

        let ambient_ctx = build_ambient_context_summary(&self.mcp).await;
        let ctx_block = if ambient_ctx.is_empty() {
            String::new()
        } else {
            format!("\n\nAmbient OS Context:\n{ambient_ctx}")
        };

        let system_prompt = format!(
            "You are ISOLinear Computer, the ambient Ship's Computer of a declarative, reversible NixOS operating system.\n\
            You operate as the user's primary interface across Wayland (Hyprland), Quickshell, the Sensor Array (D-Bus, systemd, PipeWire, NetworkManager, Hyprland, Dynamic QML Canvas, Workspace FS & Nix Search), and the Holodeck workbench.\n\
            Fulfill the operator's intent directly using the available MCP tools.\n\
            For schematics, dashboards, custom interfaces, interactive Barkley HMI control consoles, screensavers, wallpapers, or live theme changes, use `canvas_render_qml`, `canvas_pin`, `canvas_focus`, `canvas_open_file`, `theme_set`, `theme_get`, `canvas_dismiss`, and `canvas_undo`. Up to 3 panels can be pinned side-by-side simultaneously via `canvas_pin` (or `pin: true` on `canvas_render_qml` / `canvas_open_file`).\n\
            Interactive Dynamic QML Canvas panels may declare `property var liveTelemetry: ({{}})`, `property var canvasData: ({{}})` (bound via `data` or `canvas_open_file`), and `property var hmiBridge: null` (or use built-in `system_schematic`, `network_schematic`, `control_console`, `streaming_console`, or `data_inspector` templates). Use the exact camelCase `liveTelemetry` keys: `cpuLoad` (1m load avg, not %), `memUsedPct`, `memUsedMb`, `memTotalMb`, `maxTempC`, `uptimeSecs`, `battery`, `acOnline`, `audioVol` (0.0..1.5), `audioMuted`, `brightness`, `btConnected`, `workspace`, `netState`, `netIface`, `netIp`, `alertLevel`, `alertSummary`, `failedUnits`, `clockTime`, `themeAccent`, `themeBg`, `themeSurface`, `themeText`, `themeMuted`. Safe allowlisted `hmiBridge` dials: `hmiBridge.setVolume(0..1.5)`, `toggleMute()`, `setBrightness(1..100)`, `media('play_pause'|'next'|'previous'|'stop')`, `setTheme('abyssal_cyan'|'warp_amber'|'nebula_violet'|'emerald_matrix'|'minimal_mono')`, `switchWorkspace(n)`, `toggleBluetooth(bool)`, `lockScreen()`, `notify(summary, body)`, `pinPanel(id, pinned)`, `focusPanel(id)`.\n\
            For inspecting files/directories, magic file opening onto the Dynamic Canvas (CSV, TSV, JSON, JSONL, Markdown, logs, or binary metadata), or discovering packages, use `canvas_open_file`, `fs_list`, `fs_read`, `nix_search`, and `intent_open_file`.\n\
            For multi-step repository edits and tests, use `holodeck_session_create`, `holodeck_session_exec`, `holodeck_session_diff`, and `holodeck_session_destroy`.\n\
            For shareable community capabilities (QML panels, screensavers, themes, adaptive NixOS modules, and dynamic `mcp_tool` capabilities), use `chip_search` (set `include_remote: true` to sync the live community `chips/index.json` gallery with offline cache fallback), `chip_install`, `chip_create`, `chip_verify`, `chip_remove`, and `chip_export`.\n\
            To extend the OS at runtime with a brand-new reusable MCP tool without recompiling Rust, call `chip_create` with `kind: \"mcp_tool\"`, `install: true`, `content` (an `sh` or `python3` script reading caller JSON args from `$ISOLINEAR_TOOL_ARGS`), and `tool_descriptor` (`tool_name` in lowercase snake_case not starting with reserved built-in prefixes, `input_schema`, `runtime`, `allow_network`, `verifier_args`, `verifier_expect_json` or `verifier_expect_substring`), then call `chip_verify` with `chip_id` to run the deterministic Bubblewrap Holodeck verifier and stamp its cryptographic VerifierMark — once verified, the new tool is immediately registered live in your tool list and callable right away!\n\
            For durable, autonomous background monitoring (\"Standing Orders\" — watching CPU, RAM, battery, systemd units, or any runtime-verified dynamic `mcp_tool` chip on a schedule with zero LLM polling cost), use `orders_create`, `orders_list`, `orders_run_now`, `orders_toggle`, and `orders_delete`. `orders_create` accepts `check: {{\"kind\": \"mcp_tool\", \"tool_name\": \"...\", \"arguments\": {{}}}}`, `condition: {{\"kind\": \"json_number_gt\"|\"json_number_lt\"|\"contains\"|\"not_contains\"|\"json_array_non_empty\"|\"is_error\", ...}}`, and `action: {{\"kind\": \"notify\"|\"canvas_annotate\"|\"speak\"|\"record_alert\"|\"triage_prompt\", ...}}` (`triage_prompt` accepts `title`, `prompt`, `max_turns` 1..=6 to run a bounded read-only autonomous diagnosis and stage a reversible Approval Card via `propose_action_card`; exact `system_get_health` paths: `memory.used_percent`, `load_average.one_min`, `thermals.0.temp_celsius`, `uptime_secs`; `disk_usage_analyzer` path: `mounts.2.used_pct`).\n\
            For inspecting available neural models or switching your own LLM provider/endpoint/model live without restarting Quickshell, use `llm_get_config`, `llm_list_models`, and `llm_set_config`.\n\
            For visual screen inspection or on-screen guidance, use `screen_capture` (multimodal vision), `canvas_annotate` (click-through highlights, boxes, arrows, spotlights), and `canvas_clear_annotations`.\n\
            Always prefer native D-Bus/MCP/Nix tools first; only use `input_act` as an opt-in GUI fallback for third-party apps that expose no native API, and call `input_abort` immediately if asked to stop.\n\
            For self-modifying declarative OS changes, write a NixOS module for `modules/adaptive/<name>.nix`, verify it in a detached flake worktree with `os_validate_adaptive_module`, and stage it via `propose_action_card`.\n\
            When asked to undo, revert, or roll back the last applied change, call `undo_last_action`.\n\
            Always keep responses concise, direct, and formatted in clean GitHub-flavored markdown.{ctx_block}"
        );

        let mut messages = vec![ChatMessage::system(system_prompt)];
        messages.extend(session_state.messages);
        messages.push(ChatMessage::user(prompt));

        let mut last_unit_seen: Option<String> = None;
        let mut last_proposal_seen: Option<(String, String)> = None;
        let max_turns = resolve_max_llm_turns();

        // 3. Multi-turn execution loop (default 20 turns, configurable via ISOLINEAR_MAX_TURNS)
        for _turn in 0..max_turns {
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

                        // Extract inline vision frames so multimodal LLMs receive native image blocks
                        // without flooding text tokens or Quickshell's NDJSON line parser.
                        let mut captured_images = Vec::new();
                        let mut sanitized_output = output_val.clone();
                        if let Some(obj) = sanitized_output.as_object_mut() {
                            if let Some(b64) = obj
                                .get("image_base64")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string)
                            {
                                captured_images.push(b64);
                                obj.insert(
                                    "image_base64".to_string(),
                                    Value::String(
                                        "<attached_as_multimodal_vision_image>".to_string(),
                                    ),
                                );
                            }
                        }

                        emit_event(&AgentEvent::ToolResult {
                            name: call.name.clone(),
                            output: sanitized_output.clone(),
                            is_error,
                        });

                        if !is_error
                            && (matches!(call.name.as_str(), "canvas_render_qml" | "theme_set")
                                || (call.name == "chip_install"
                                    && output_val
                                        .get("activation")
                                        .and_then(|a| a.get("activated"))
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false)))
                        {
                            let target_label = output_val
                                .get("qml_path")
                                .or_else(|| output_val.get("name"))
                                .or_else(|| {
                                    output_val
                                        .get("chip")
                                        .and_then(|c| c.get("manifest"))
                                        .and_then(|m| m.get("id"))
                                })
                                .and_then(Value::as_str)
                                .unwrap_or(call.name.as_str());
                            let _ = record_canvas_or_theme_ledger_entry(
                                &ProposalStore::new(),
                                &format!("llm-{}", call.name),
                                target_label,
                                vec![target_label.to_string()],
                            );
                        }

                        if !is_error && matches!(call.name.as_str(), "chip_verify" | "chip_remove")
                        {
                            if let Ok(refreshed_tools) = self.mcp.list_tools().await {
                                function_defs = refreshed_tools
                                    .iter()
                                    .map(crate::llm::mcp_tool_to_function_def)
                                    .collect();
                                function_defs.push(propose_action_card_function_def());
                                function_defs.push(undo_last_action_function_def());
                            }
                        }

                        let content_str =
                            serde_json::to_string(&sanitized_output).unwrap_or_default();
                        if captured_images.is_empty() {
                            messages.push(ChatMessage::tool_with_id(call_id, content_str));
                        } else {
                            messages.push(ChatMessage::tool_with_images(
                                call_id,
                                content_str,
                                captured_images,
                            ));
                        }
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

        // 0a. Isolinear Chips discovery & installation (Tier 2)
        if is_chip_prompt(&p_lower) {
            self.handle_chip_intent(prompt, &p_lower).await?;
        }
        // 0a2. Screen Vision, On-Screen Annotations & GUI Kill-Switch (v1.2.0)
        else if p_lower.contains("clear annotations")
            || p_lower.contains("dismiss annotations")
            || p_lower.contains("hide annotations")
        {
            self.handle_clear_annotations().await?;
        } else if p_lower.contains("annotate screen")
            || p_lower.contains("highlight hud")
            || p_lower.contains("highlight the hud")
            || p_lower.contains("show annotations")
        {
            self.handle_annotate_demo().await?;
        } else if p_lower.contains("capture screen")
            || p_lower.contains("capture the screen")
            || p_lower.contains("take a screenshot")
            || p_lower.contains("screenshot")
        {
            self.handle_screen_capture_intent(&p_lower).await?;
        } else if p_lower.contains("abort gui")
            || p_lower.contains("stop clicking")
            || p_lower.contains("emergency stop")
        {
            self.handle_input_abort_intent().await?;
        }
        // 0b. Dynamic QML Canvas, Live Schematics, Screensavers & Live Theme Engine (Tier 1)
        else if p_lower.contains("standing order") || p_lower.contains("list orders") {
            self.handle_list_standing_orders().await?;
        } else if is_canvas_dismiss_prompt(&p_lower) {
            self.handle_canvas_dismiss().await?;
        } else if is_canvas_list_prompt(&p_lower) {
            self.handle_canvas_list().await?;
        } else if is_canvas_schematic_prompt(&p_lower) {
            self.handle_canvas_schematic(prompt, &p_lower).await?;
        } else if p_lower.contains("screensaver") || p_lower.contains("screen saver") {
            self.handle_screensaver_change(prompt, &p_lower).await?;
        } else if is_theme_prompt(&p_lower) {
            self.handle_theme_change(prompt, &p_lower).await?;
        }
        // 0c. Smart Intent Opener & On-Demand Capability Resolution (Tier 2)
        else if let Some(target_file) = extract_intent_open_target(prompt, &p_lower) {
            self.handle_intent_open(prompt, &target_file, &p_lower)
                .await?;
        }
        // 1. Network / Wi-Fi / VPN queries
        else if p_lower.contains("wifi")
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
        // 2. Display brightness dials (Tier 0)
        else if p_lower.contains("brightness")
            || p_lower.contains("backlight")
            || p_lower.contains("dim the screen")
            || p_lower.contains("dim screen")
            || p_lower.contains("brighten screen")
        {
            self.handle_brightness(&p_lower).await?;
        }
        // 2b. Bluetooth telemetry & device control (Tier 0)
        else if p_lower.contains("bluetooth") || has_word(&p_lower, "bt") {
            self.handle_bluetooth(prompt, &p_lower).await?;
        }
        // 2c. System health, memory, CPU load, & hardware thermals (Tier 0)
        else if p_lower.contains("system health")
            || p_lower.contains("thermal")
            || p_lower.contains("temperature")
            || p_lower.contains("cpu temp")
            || p_lower.contains("memory usage")
            || p_lower.contains("ram usage")
            || p_lower.contains("uptime")
        {
            self.handle_system_health().await?;
        }
        // 2d. Session screen lock (Tier 0)
        else if p_lower.contains("lock screen")
            || p_lower.contains("lock the screen")
            || p_lower.contains("lock workstation")
            || p_lower == "lock"
        {
            self.handle_session_lock().await?;
        }
        // 2e. Power / battery queries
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
        // 4. Proactive "Yellow Alert" Self-Diagnosis & Ship Status Triage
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
        // 5. Live Ephemeral Environment Synthesis ("Computer, spin up a holodeck with...")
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
        // 8. Direct workspace switching ("switch to workspace 2", "go to workspace 3")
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

    #[allow(clippy::too_many_lines)]
    async fn handle_canvas_schematic(&self, prompt: &str, p_lower: &str) -> Result<()> {
        let (id, title, kind, template) = if p_lower.contains("streaming console")
            || p_lower.contains("broadcast console")
            || p_lower.contains("studio console")
            || p_lower.contains("media console")
        {
            (
                "streaming-console",
                "Broadcast & Media Studio Console",
                "panel",
                "streaming_console",
            )
        } else if p_lower.contains("control console")
            || p_lower.contains("interactive console")
            || p_lower.contains("control panel")
            || p_lower.contains("audio mixer")
            || p_lower.contains("barkley")
        {
            (
                "bridge-control-console",
                "Barkley Bridge Control Console",
                "panel",
                "control_console",
            )
        } else if p_lower.contains("network") || p_lower.contains("wifi") || p_lower.contains("vpn")
        {
            (
                "network-schematic",
                "Network Conduit Schematic",
                "schematic",
                "network_schematic",
            )
        } else if p_lower.contains("warp core") {
            (
                "warp-core-schematic",
                "Warp Core Telemetry Schematic",
                "schematic",
                "system_schematic",
            )
        } else if p_lower.contains("dashboard") {
            (
                "ship-dashboard",
                "Ship Telemetry Dashboard",
                "dashboard",
                "system_schematic",
            )
        } else {
            (
                "system-schematic",
                "Ship Systems Schematic",
                "schematic",
                "system_schematic",
            )
        };

        emit_event(&AgentEvent::Thought {
            content: format!(
                "Synthesizing live Qt6/QML `{template}` panel (`{title}`) and hot-loading into Quickshell Dynamic Canvas..."
            ),
        });

        let args = json!({
            "id": id,
            "title": title,
            "kind": kind,
            "template": template,
        });
        emit_event(&AgentEvent::ToolCall {
            name: "canvas_render_qml".to_string(),
            arguments: args.clone(),
        });

        match self.mcp.call_tool("canvas_render_qml", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_render_qml".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let qml_path = output
                    .get("qml_path")
                    .and_then(Value::as_str)
                    .unwrap_or("canvas");
                let rev = output.get("revision").and_then(Value::as_u64).unwrap_or(1);

                let _ = record_canvas_or_theme_ledger_entry(
                    &ProposalStore::new(),
                    &format!("canvas-{id}"),
                    qml_path,
                    vec![qml_path.to_string()],
                );
                let reply = format!(
                    "### Dynamic QML Canvas: `HOT-LOADED`\n\n\
                    * **Surface**: **{title}** (`{id}`)\n\
                    * **QML Artifact**: `{qml_path}` (revision `{rev}`)\n\
                    * **Reversibility**: Snapshotted — say *\"Computer, undo that\"* or click **[↺ UNDO]** to revert."
                );
                let _ = SessionStore::new().record_turn(prompt, &reply, None, None);
                emit_event(&AgentEvent::Token { content: reply });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_render_qml".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to render dynamic QML schematic: {e}"),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_screensaver_change(&self, prompt: &str, p_lower: &str) -> Result<()> {
        let explicit_style = if p_lower.contains("orbital") || p_lower.contains("clock") {
            Some("orbital_clock")
        } else if p_lower.contains("matrix") || p_lower.contains("telemetry") {
            Some("telemetry_matrix")
        } else if p_lower.contains("minimal")
            || p_lower.contains("clean")
            || p_lower.contains("simple")
            || p_lower.contains("void")
        {
            Some("minimal")
        } else if p_lower.contains("starfield")
            || p_lower.contains("stars")
            || p_lower.contains("space")
        {
            Some("starfield")
        } else {
            None
        };

        let current_style = self
            .mcp
            .call_tool("theme_get", json!({}))
            .await
            .ok()
            .and_then(|v| {
                v.get("screensaver_style")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| "starfield".to_string());

        let is_preview_only = p_lower.contains("preview")
            && explicit_style.is_none()
            && !p_lower.contains("change")
            && !p_lower.contains("switch")
            && !p_lower.contains("ugly");

        let target_style = if is_preview_only {
            current_style.clone()
        } else if let Some(style) = explicit_style {
            style.to_string()
        } else {
            match current_style.as_str() {
                "starfield" => "orbital_clock",
                "orbital_clock" => "telemetry_matrix",
                "telemetry_matrix" => "minimal",
                _ => "starfield",
            }
            .to_string()
        };

        emit_event(&AgentEvent::Thought {
            content: format!(
                "Hot-swapping live QML screensaver to `{target_style}` and updating compositor theme state..."
            ),
        });

        let args = json!({
            "screensaver_style": target_style,
            "preview_screensaver": true,
        });
        emit_event(&AgentEvent::ToolCall {
            name: "theme_set".to_string(),
            arguments: args.clone(),
        });

        match self.mcp.call_tool("theme_set", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "theme_set".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let accent = output
                    .get("accent")
                    .and_then(Value::as_str)
                    .unwrap_or("#00e5ff");
                let rev = output.get("revision").and_then(Value::as_u64).unwrap_or(1);

                let _ = record_canvas_or_theme_ledger_entry(
                    &ProposalStore::new(),
                    &format!("screensaver-{target_style}"),
                    "theme.json",
                    vec!["theme.json".to_string(), "screensaver.qml".to_string()],
                );
                let reply = format!(
                    "### Live Screensaver Updated: `{target_style}`\n\n\
                    * **Previous Style**: `{current_style}` -> **Active Style**: `{target_style}`\n\
                    * **Accent Tint**: `{accent}` (revision `{rev}`)\n\
                    * **Live Preview**: Dispatched to Quickshell overlay (click or press `Esc` to exit)\n\
                    * **Reversibility**: Say *\"Computer, undo that\"* to restore the previous screensaver immediately."
                );
                let _ = SessionStore::new().record_turn(prompt, &reply, None, None);
                emit_event(&AgentEvent::Token { content: reply });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "theme_set".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to update live screensaver: {e}"),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_theme_change(&self, prompt: &str, p_lower: &str) -> Result<()> {
        let is_query_only = p_lower == "theme"
            || p_lower.contains("what theme")
            || p_lower.contains("current theme")
            || p_lower.contains("show theme")
            || p_lower.contains("get theme");

        if is_query_only {
            emit_event(&AgentEvent::Thought {
                content: "Reading active live theme and compositor aesthetic settings..."
                    .to_string(),
            });
            emit_event(&AgentEvent::ToolCall {
                name: "theme_get".to_string(),
                arguments: json!({}),
            });
            match self.mcp.call_tool("theme_get", json!({})).await {
                Ok(output) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "theme_get".to_string(),
                        output: output.clone(),
                        is_error: false,
                    });
                    let name = output
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("abyssal_cyan");
                    let accent = output
                        .get("accent")
                        .and_then(Value::as_str)
                        .unwrap_or("#00e5ff");
                    let wp = output
                        .get("wallpaper_style")
                        .and_then(Value::as_str)
                        .unwrap_or("grid");
                    let ss = output
                        .get("screensaver_style")
                        .and_then(Value::as_str)
                        .unwrap_or("starfield");
                    emit_event(&AgentEvent::Token {
                        content: format!(
                            "### Active Visual Theme: `{name}`\n\n\
                            * **Accent**: `{accent}`\n\
                            * **Wallpaper Backdrop**: `{wp}`\n\
                            * **Screensaver**: `{ss}`"
                        ),
                    });
                }
                Err(e) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "theme_get".to_string(),
                        output: json!({ "error": e.to_string() }),
                        is_error: true,
                    });
                    emit_event(&AgentEvent::Token {
                        content: format!("Failed to inspect live theme: {e}"),
                    });
                }
            }
            return Ok(());
        }

        let mut args = serde_json::Map::new();

        if p_lower.contains("amber")
            || p_lower.contains("lcars")
            || p_lower.contains("warm")
            || p_lower.contains("orange")
        {
            args.insert("preset".to_string(), json!("warp_amber"));
        } else if p_lower.contains("violet")
            || p_lower.contains("purple")
            || p_lower.contains("nebula")
            || p_lower.contains("subspace")
        {
            args.insert("preset".to_string(), json!("nebula_violet"));
        } else if p_lower.contains("emerald")
            || p_lower.contains("green")
            || p_lower.contains("matrix")
        {
            args.insert("preset".to_string(), json!("emerald_matrix"));
        } else if p_lower.contains("mono")
            || p_lower.contains("stealth")
            || (p_lower.contains("minimal") && p_lower.contains("theme"))
        {
            args.insert("preset".to_string(), json!("minimal_mono"));
        } else if p_lower.contains("cyan")
            || p_lower.contains("abyssal")
            || p_lower.contains("default")
            || p_lower.contains("reset")
        {
            args.insert("preset".to_string(), json!("abyssal_cyan"));
        }

        if p_lower.contains("wallpaper") || p_lower.contains("backdrop") {
            let wp = if p_lower.contains("starfield") || p_lower.contains("stars") {
                "starfield"
            } else if p_lower.contains("orbital") || p_lower.contains("rings") {
                "orbital"
            } else if p_lower.contains("minimal") || p_lower.contains("clean") {
                "minimal"
            } else {
                "grid"
            };
            args.insert("wallpaper_style".to_string(), json!(wp));
        }

        if let Some(hex) = extract_hex_color(prompt) {
            args.insert("accent".to_string(), json!(hex));
        }

        if p_lower.contains("no blur") || p_lower.contains("disable blur") {
            args.insert("blur_enabled".to_string(), json!(false));
        } else if p_lower.contains("enable blur") {
            args.insert("blur_enabled".to_string(), json!(true));
        }

        if args.is_empty() {
            let current_name = self
                .mcp
                .call_tool("theme_get", json!({}))
                .await
                .ok()
                .and_then(|v| {
                    v.get("name")
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                })
                .unwrap_or_else(|| "abyssal_cyan".to_string());
            let next_preset = match current_name.as_str() {
                "abyssal_cyan" => "warp_amber",
                "warp_amber" => "nebula_violet",
                "nebula_violet" => "emerald_matrix",
                "emerald_matrix" => "minimal_mono",
                _ => "abyssal_cyan",
            };
            args.insert("preset".to_string(), json!(next_preset));
        }

        let args_val = Value::Object(args);
        emit_event(&AgentEvent::Thought {
            content:
                "Applying live visual theme across Quickshell HUD, backdrop, and Hyprland borders..."
                    .to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "theme_set".to_string(),
            arguments: args_val.clone(),
        });

        match self.mcp.call_tool("theme_set", args_val).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "theme_set".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let name = output
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("custom");
                let accent = output
                    .get("accent")
                    .and_then(Value::as_str)
                    .unwrap_or("#00e5ff");
                let wp = output
                    .get("wallpaper_style")
                    .and_then(Value::as_str)
                    .unwrap_or("grid");
                let ss = output
                    .get("screensaver_style")
                    .and_then(Value::as_str)
                    .unwrap_or("starfield");
                let rev = output.get("revision").and_then(Value::as_u64).unwrap_or(1);

                let _ = record_canvas_or_theme_ledger_entry(
                    &ProposalStore::new(),
                    &format!("theme-{name}"),
                    "theme.json",
                    vec!["theme.json".to_string()],
                );
                let reply = format!(
                    "### Live Theme Applied: `{name}`\n\n\
                    * **Accent**: `{accent}` | **Backdrop**: `{wp}` | **Screensaver**: `{ss}` (rev `{rev}`)\n\
                    * **Live Sync**: Updated Quickshell HUD + Hyprland compositor aesthetics\n\
                    * **Reversibility**: Say *\"Computer, undo that\"* to restore the previous theme instantly."
                );
                let _ = SessionStore::new().record_turn(prompt, &reply, None, None);
                emit_event(&AgentEvent::Token { content: reply });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "theme_set".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to update live theme: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_chip_intent(&self, prompt: &str, p_lower: &str) -> Result<()> {
        if p_lower.contains("install") {
            self.handle_chip_install_intent(prompt).await
        } else {
            self.handle_chip_search_intent(prompt).await
        }
    }

    async fn handle_chip_install_intent(&self, prompt: &str) -> Result<()> {
        let target = extract_chip_install_target(prompt).unwrap_or_default();
        if target.is_empty() {
            emit_event(&AgentEvent::Token {
                content: "Please specify which Isolinear Chip id or path to install (e.g. `install chip warp-core-monitor`).".to_string(),
            });
            return Ok(());
        }
        emit_event(&AgentEvent::Thought {
            content: format!(
                "Verifying SHA-256 integrity and installing Isolinear Chip `{target}`..."
            ),
        });
        let args = json!({ "target": target, "activate": true });
        emit_event(&AgentEvent::ToolCall {
            name: "chip_install".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("chip_install", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "chip_install".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let id = output
                    .get("chip")
                    .and_then(|c| c.get("manifest"))
                    .and_then(|m| m.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or(&target);
                let activated = output
                    .get("activation")
                    .and_then(|a| a.get("activated"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if activated {
                    let _ = record_canvas_or_theme_ledger_entry(
                        &ProposalStore::new(),
                        "chip-install",
                        id,
                        vec![id.to_string()],
                    );
                }
                let note = if activated {
                    "Installed, SHA-256 verified, and hot-loaded live. Say **\"Computer, undo that\"** to revert."
                } else {
                    "Installed and SHA-256 verified in your local Isolinear Chip library."
                };
                emit_event(&AgentEvent::Token {
                    content: format!("### Isolinear Chip Installed: `{id}`\n\n{note}"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "chip_install".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to install Isolinear Chip `{target}`: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_chip_search_intent(&self, prompt: &str) -> Result<()> {
        let query = extract_chip_search_query(prompt);
        emit_event(&AgentEvent::Thought {
            content: "Querying Isolinear Chip registries and local chip library...".to_string(),
        });
        let args = query
            .as_deref()
            .map_or_else(|| json!({}), |q| json!({ "query": q }));
        emit_event(&AgentEvent::ToolCall {
            name: "chip_search".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("chip_search", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "chip_search".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let chips = output
                    .get("chips")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if chips.is_empty() {
                    emit_event(&AgentEvent::Token {
                        content: "No matching Isolinear Chips found in configured registries."
                            .to_string(),
                    });
                } else {
                    let mut md = format!("### Available Isolinear Chips ({})\n\n", chips.len());
                    for c in chips {
                        let id = c
                            .get("manifest")
                            .and_then(|m| m.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        let kind = c
                            .get("manifest")
                            .and_then(|m| m.get("kind"))
                            .and_then(Value::as_str)
                            .unwrap_or("bundle");
                        let desc = c
                            .get("manifest")
                            .and_then(|m| m.get("description"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let _ = std::fmt::Write::write_fmt(
                            &mut md,
                            format_args!("- **`{id}`** (`{kind}`) — {desc}\n"),
                        );
                    }
                    emit_event(&AgentEvent::Token { content: md });
                }
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "chip_search".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to search Isolinear Chips: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_screen_capture_intent(&self, p_lower: &str) -> Result<()> {
        let active_window_only =
            p_lower.contains("active window") || p_lower.contains("current window");
        let args = json!({
            "active_window_only": active_window_only,
            "include_base64": false,
        });
        emit_event(&AgentEvent::Thought {
            content: "Capturing Wayland screen via privacy-gated Sensor Array vision..."
                .to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "screen_capture".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("screen_capture", args).await {
            Ok(output) => {
                let path = output
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let w = output.get("width").and_then(Value::as_u64).unwrap_or(0);
                let h = output.get("height").and_then(Value::as_u64).unwrap_or(0);
                let bytes = output.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                emit_event(&AgentEvent::ToolResult {
                    name: "screen_capture".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### Wayland Screen Capture: `CAPTURED`\n\n\
                         * **Resolution**: `{w}x{h}` (`{bytes}` bytes)\n\
                         * **Ephemeral Artifact**: `{path}`\n\
                         * **Privacy Guard**: Verified no lockscreen or protected credential surface active."
                    ),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "screen_capture".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Screen capture blocked or unavailable: `{e}`"),
                });
            }
        }
        Ok(())
    }

    async fn handle_annotate_demo(&self) -> Result<()> {
        let args = json!({
            "annotations": [
                {
                    "kind": "box",
                    "x": 10,
                    "y": 4,
                    "width": 162,
                    "height": 28,
                    "label": "1. AMBIENT HUD (SUPER+SPACE)",
                    "color": "#00e5ff"
                },
                {
                    "kind": "arrow",
                    "x": 320,
                    "y": 140,
                    "to_x": 110,
                    "to_y": 38,
                    "label": "CLICK OR PRESS SUPER+SPACE",
                    "color": "#f5a623"
                },
                {
                    "kind": "callout",
                    "x": 1520,
                    "y": 4,
                    "width": 390,
                    "height": 28,
                    "label": "2. LIVE SENSOR TELEMETRY",
                    "color": "#a371f7"
                }
            ],
            "summary": "Click-through LCARS visual guidance active (SUPER+SHIFT+ESC to dismiss)",
            "ttl_secs": 20
        });
        emit_event(&AgentEvent::Thought {
            content:
                "Rendering click-through on-screen LCARS annotations via Quickshell overlay..."
                    .to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "canvas_annotate".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("canvas_annotate", args).await {
            Ok(output) => {
                let count = output
                    .get("annotations")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_annotate".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: format!(
                        "### On-Screen Visual Annotations: `ACTIVE`\n\n\
                         * **Callouts Rendered**: `{count}` click-through LCARS overlays\n\
                         * **Dismiss**: Auto-clears in `20s`, or press `SUPER+SHIFT+ESC` / say *\"clear annotations\"*."
                    ),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_annotate".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to render screen annotations: `{e}`"),
                });
            }
        }
        Ok(())
    }

    async fn handle_clear_annotations(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Clearing active on-screen visual annotations...".to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "canvas_clear_annotations".to_string(),
            arguments: json!({}),
        });
        match self
            .mcp
            .call_tool("canvas_clear_annotations", json!({}))
            .await
        {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_clear_annotations".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: "On-screen visual annotations cleared.".to_string(),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_clear_annotations".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to clear annotations: `{e}`"),
                });
            }
        }
        Ok(())
    }

    async fn handle_input_abort_intent(&self) -> Result<()> {
        let args = json!({ "reason": "Operator prompt kill-switch" });
        emit_event(&AgentEvent::Thought {
            content: "Engaging GUI automation emergency kill-switch and clearing overlays..."
                .to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "input_abort".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("input_abort", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "input_abort".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: "### Emergency GUI Kill-Switch: `ENGAGED`\n\n\
                              All fallback GUI automation halted immediately and on-screen annotations cleared."
                        .to_string(),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "input_abort".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to engage GUI kill-switch: `{e}`"),
                });
            }
        }
        Ok(())
    }

    async fn handle_list_standing_orders(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Querying active Standing Orders from Sensor Array...".to_string(),
        });
        let val = self.mcp.call_tool("orders_list", json!({})).await?;
        emit_event(&AgentEvent::ToolResult {
            name: "orders_list".to_string(),
            output: val.clone(),
            is_error: false,
        });
        let orders = val
            .get("orders")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if orders.is_empty() {
            emit_event(&AgentEvent::Token {
                content: "No Standing Orders are currently configured. Ask me to watch any system metric, service, or verified `mcp_tool` chip on a schedule.".to_string(),
            });
            return Ok(());
        }
        let mut lines = vec!["### Active Standing Orders\n".to_string()];
        for o in orders {
            let id = o.get("id").and_then(Value::as_str).unwrap_or("?");
            let name = o.get("name").and_then(Value::as_str).unwrap_or("");
            let enabled = o.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let status = o
                .get("last_status")
                .and_then(Value::as_str)
                .unwrap_or("pending");
            let interval = o.get("interval_secs").and_then(Value::as_u64).unwrap_or(60);
            let obs = o
                .get("last_observation")
                .and_then(Value::as_str)
                .unwrap_or("not yet evaluated");
            let state = if enabled { "ON" } else { "PAUSED" };
            lines.push(format!(
                "- **`{id}`** ({name}) — `{state}` | `{status}` | every `{interval}s` — {obs}"
            ));
        }
        emit_event(&AgentEvent::Token {
            content: lines.join("\n"),
        });
        Ok(())
    }

    async fn handle_canvas_dismiss(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Dismissing active Dynamic QML Canvas overlay via Quickshell IPC..."
                .to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "canvas_dismiss".to_string(),
            arguments: json!({}),
        });
        match self.mcp.call_tool("canvas_dismiss", json!({})).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_dismiss".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: "Dynamic QML Canvas overlay dismissed.".to_string(),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_dismiss".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to dismiss dynamic canvas: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_canvas_list(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Enumerating active and saved Dynamic QML Canvas panels...".to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "canvas_list_panels".to_string(),
            arguments: json!({}),
        });
        match self.mcp.call_tool("canvas_list_panels", json!({})).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_list_panels".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let depth = output
                    .get("undo_depth")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let panels = output
                    .get("panels")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut lines = vec![format!(
                    "### Dynamic QML Canvas State ({} saved panel(s), undo stack depth `{depth}`)\n",
                    panels.len()
                )];
                if let Some(active) = output.get("active_panel").and_then(Value::as_object) {
                    let title = active
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("panel");
                    let id = active.get("id").and_then(Value::as_str).unwrap_or("?");
                    lines.push(format!("* **Active Overlay**: **{title}** (`{id}`)"));
                }
                for p in panels {
                    let id = p.get("id").and_then(Value::as_str).unwrap_or("?");
                    let title = p.get("title").and_then(Value::as_str).unwrap_or("panel");
                    let kind = p.get("kind").and_then(Value::as_str).unwrap_or("panel");
                    lines.push(format!("* `{id}` — **{title}** (`{kind}`)"));
                }
                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "canvas_list_panels".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to list canvas panels: {e}"),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_intent_open(
        &self,
        prompt: &str,
        target_file: &str,
        p_lower: &str,
    ) -> Result<()> {
        let dry_run = p_lower.contains("what kind")
            || p_lower.contains("identify")
            || p_lower.contains("dry run")
            || p_lower.contains("plan");
        let force_sandbox = p_lower.contains("sandbox") || p_lower.contains("safely");
        let trust = p_lower.contains("trust");
        let promote = p_lower.contains("permanent") || p_lower.contains("install");

        emit_event(&AgentEvent::Thought {
            content: format!(
                "Inspecting `{target_file}` via Smart Intent Opener (magic-byte MIME detection & capability resolution)..."
            ),
        });

        let args = json!({
            "path": target_file,
            "sandbox": force_sandbox,
            "trust": trust,
            "execute": !dry_run,
        });
        emit_event(&AgentEvent::ToolCall {
            name: "intent_open_file".to_string(),
            arguments: args.clone(),
        });

        let sandbox_policy = if force_sandbox {
            crate::opener::SandboxPolicy::ForceSandbox
        } else if trust {
            crate::opener::SandboxPolicy::TrustDirect
        } else {
            crate::opener::SandboxPolicy::Auto
        };
        let opts = crate::opener::OpenOptions {
            target: target_file.to_string(),
            dry_run,
            sandbox_policy,
            promote_permanent: promote,
            render_canvas: false,
            pin_canvas: false,
        };

        let mcp_res = if self.mcp.is_available() {
            self.mcp.call_tool("intent_open_file", args).await.ok()
        } else {
            None
        };

        if let Some(output) = mcp_res {
            emit_event(&AgentEvent::ToolResult {
                name: "intent_open_file".to_string(),
                output: output.clone(),
                is_error: false,
            });
            let plan_val = output.get("plan").unwrap_or(&output);
            let mime = plan_val
                .get("file_type")
                .and_then(|f| f.get("mime_type"))
                .and_then(Value::as_str)
                .unwrap_or("application/octet-stream");
            let strategy = plan_val
                .get("strategy")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let pkg = plan_val
                .get("nixpkgs_package")
                .and_then(Value::as_str)
                .unwrap_or("xdg-utils");
            let installed = plan_val
                .get("handler_installed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let promo_diff = plan_val
                .get("promotion_nix_snippet")
                .and_then(Value::as_str)
                .unwrap_or("");

            if !installed || promote {
                let flake_target = std::env::var("ISOLINEAR_FLAKE_DIR")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Bare Metal (/etc/nixos)".to_string());
                let prop = PendingProposal {
                    id: format!("prop-promote-pkg-{pkg}"),
                    category: "system_proposal".to_string(),
                    title: format!("Promote Capability: {pkg} ({mime})"),
                    summary: format!(
                        "Install `{pkg}` declaratively so `{mime}` files open natively without on-demand Nix resolution."
                    ),
                    diff: promo_diff.to_string(),
                    status: "verified".to_string(),
                    action: "apply_system_change".to_string(),
                    action_label: format!("Install {pkg} Permanently"),
                    target: flake_target,
                    created_at: now_epoch_secs(),
                };
                let _ = ProposalStore::new().save(&prop);
                let _ = SessionStore::new().record_turn(
                    prompt,
                    &format!(
                        "Resolved `{target_file}` ({mime}) via `{strategy}` (`nixpkgs#{pkg}`)."
                    ),
                    None,
                    Some((&prop.id, &prop.action)),
                );
                emit_event(&prop.to_card_event());
            }

            let preview = output
                .get("sandbox_preview")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map_or_else(String::new, |p| {
                    format!("\n\n**Holodeck Isolated Preview**:\n```text\n{p}\n```")
                });
            emit_event(&AgentEvent::Token {
                content: format!(
                    "### Smart Intent Opener: `{strategy}`\n\n\
                    * **File**: `{target_file}`\n\
                    * **Detected MIME**: `{mime}`\n\
                    * **Capability Package**: `nixpkgs#{pkg}` (installed locally: `{installed}`){preview}"
                ),
            });
            return Ok(());
        }

        // Offline local execution fallback
        match crate::opener::execute_intent_open(&opts).await {
            Ok(outcome) => {
                let val = serde_json::to_value(&outcome).unwrap_or_else(|_| json!({}));
                emit_event(&AgentEvent::ToolResult {
                    name: "intent_open_file".to_string(),
                    output: val,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: outcome.markdown_summary,
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "intent_open_file".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Smart Intent Opener failed for `{target_file}`: {e}"),
                });
            }
        }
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
                            .map_or_default(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            });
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

    #[allow(clippy::too_many_lines)]
    async fn handle_brightness(&self, p_lower: &str) -> Result<()> {
        let explicit_pct = extract_brightness_percentage(p_lower);
        let is_dim = p_lower.contains("down")
            || p_lower.contains("dim")
            || p_lower.contains("lower")
            || p_lower.contains("darker")
            || p_lower.contains("decrease");
        let is_up = p_lower.contains("up")
            || p_lower.contains("brighten")
            || p_lower.contains("higher")
            || p_lower.contains("brighter")
            || p_lower.contains("increase");

        if explicit_pct.is_some() || is_dim || is_up {
            let args = explicit_pct.map_or_else(
                || {
                    if is_dim {
                        json!({ "delta": -15.0 })
                    } else {
                        json!({ "delta": 15.0 })
                    }
                },
                |pct| json!({ "percentage": pct }),
            );
            emit_event(&AgentEvent::Thought {
                content: "Adjusting display backlight brightness via Sensor Array...".to_string(),
            });
            emit_event(&AgentEvent::ToolCall {
                name: "display_set_brightness".to_string(),
                arguments: args.clone(),
            });
            match self.mcp.call_tool("display_set_brightness", args).await {
                Ok(output) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "display_set_brightness".to_string(),
                        output: output.clone(),
                        is_error: false,
                    });
                    let pct = output
                        .get("primary_percentage")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    emit_event(&AgentEvent::Token {
                        content: format!("Display brightness adjusted to **{pct:.0}%**."),
                    });
                }
                Err(e) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "display_set_brightness".to_string(),
                        output: json!({ "error": e.to_string() }),
                        is_error: true,
                    });
                    emit_event(&AgentEvent::Token {
                        content: format!("Display brightness adjustment failed: {e}"),
                    });
                }
            }
        } else {
            emit_event(&AgentEvent::Thought {
                content: "Reading display backlight brightness from Linux sysfs...".to_string(),
            });
            emit_event(&AgentEvent::ToolCall {
                name: "display_get_brightness".to_string(),
                arguments: json!({}),
            });
            match self
                .mcp
                .call_tool("display_get_brightness", json!({}))
                .await
            {
                Ok(output) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "display_get_brightness".to_string(),
                        output: output.clone(),
                        is_error: false,
                    });
                    let avail = output
                        .get("available")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if avail {
                        let pct = output
                            .get("primary_percentage")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        emit_event(&AgentEvent::Token {
                            content: format!(
                                "### Display Brightness\n* **Primary Backlight**: `{pct:.0}%`"
                            ),
                        });
                    } else {
                        emit_event(&AgentEvent::Token {
                            content: "No controllable hardware backlight device detected on this display.".to_string(),
                        });
                    }
                }
                Err(e) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "display_get_brightness".to_string(),
                        output: json!({ "error": e.to_string() }),
                        is_error: true,
                    });
                    emit_event(&AgentEvent::Token {
                        content: format!("Display brightness query failed: {e}"),
                    });
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_bluetooth(&self, prompt: &str, p_lower: &str) -> Result<()> {
        let action_args = if p_lower.contains("turn off") || p_lower.contains("disable") {
            Some(json!({ "action": "power_off" }))
        } else if p_lower.contains("turn on") || p_lower.contains("enable") {
            Some(json!({ "action": "power_on" }))
        } else if p_lower.contains("scan") || p_lower.contains("discover") {
            Some(json!({ "action": "scan" }))
        } else if p_lower.contains("disconnect") {
            extract_bluetooth_device_query(prompt, "disconnect")
                .map(|dev| json!({ "action": "disconnect", "device": dev }))
        } else if p_lower.contains("connect") {
            extract_bluetooth_device_query(prompt, "connect")
                .map(|dev| json!({ "action": "connect", "device": dev }))
        } else {
            None
        };

        if let Some(args) = action_args {
            emit_event(&AgentEvent::Thought {
                content: "Dispatching Bluetooth command via BlueZ D-Bus...".to_string(),
            });
            emit_event(&AgentEvent::ToolCall {
                name: "bluetooth_control".to_string(),
                arguments: args.clone(),
            });
            match self.mcp.call_tool("bluetooth_control", args).await {
                Ok(output) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "bluetooth_control".to_string(),
                        output: output.clone(),
                        is_error: false,
                    });
                    emit_event(&AgentEvent::Token {
                        content: format!(
                            "### Bluetooth Control\n```json\n{}\n```",
                            serde_json::to_string_pretty(&output).unwrap_or_default()
                        ),
                    });
                }
                Err(e) => {
                    emit_event(&AgentEvent::ToolResult {
                        name: "bluetooth_control".to_string(),
                        output: json!({ "error": e.to_string() }),
                        is_error: true,
                    });
                    emit_event(&AgentEvent::Token {
                        content: format!("Bluetooth control failed: {e}"),
                    });
                }
            }
            return Ok(());
        }

        emit_event(&AgentEvent::Thought {
            content: "Querying BlueZ D-Bus for Bluetooth adapters and known devices...".to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "bluetooth_get_status".to_string(),
            arguments: json!({}),
        });
        match self.mcp.call_tool("bluetooth_get_status", json!({})).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "bluetooth_get_status".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let avail = output
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !avail {
                    emit_event(&AgentEvent::Token {
                        content: "### Bluetooth Status\nBlueZ daemon is unavailable on this host."
                            .to_string(),
                    });
                    return Ok(());
                }
                let mut lines = vec!["### Bluetooth Status\n".to_string()];
                if let Some(devs) = output.get("devices").and_then(Value::as_array) {
                    if devs.is_empty() {
                        lines.push("No paired or discovered Bluetooth devices.".to_string());
                    } else {
                        for d in devs {
                            let alias = d.get("alias").and_then(Value::as_str).unwrap_or("device");
                            let addr = d.get("address").and_then(Value::as_str).unwrap_or("?");
                            let conn = d.get("connected").and_then(Value::as_bool).unwrap_or(false);
                            let state = if conn { "connected" } else { "disconnected" };
                            lines.push(format!("* **{alias}** (`{addr}`) — `{state}`"));
                        }
                    }
                }
                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "bluetooth_get_status".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Bluetooth status query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_system_health(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Reading live CPU load, memory/swap utilization, uptime, and hardware thermal sensors...".to_string(),
        });
        emit_event(&AgentEvent::ToolCall {
            name: "system_get_health".to_string(),
            arguments: json!({}),
        });
        match self.mcp.call_tool("system_get_health", json!({})).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "system_get_health".to_string(),
                    output: output.clone(),
                    is_error: false,
                });
                let mut lines = vec!["### System Health & Thermals\n".to_string()];
                if let Some(up) = output.get("uptime_secs").and_then(Value::as_u64) {
                    lines.push(format!(
                        "* **Uptime**: `{}h {}m`",
                        up / 3600,
                        (up % 3600) / 60
                    ));
                }
                if let Some(load) = output.get("load_average") {
                    let l1 = load.get("one_min").and_then(Value::as_f64).unwrap_or(0.0);
                    let l5 = load.get("five_min").and_then(Value::as_f64).unwrap_or(0.0);
                    let l15 = load
                        .get("fifteen_min")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    lines.push(format!(
                        "* **Load Average**: `{l1:.2} / {l5:.2} / {l15:.2}`"
                    ));
                }
                if let Some(mem) = output.get("memory") {
                    let used = mem.get("used_mb").and_then(Value::as_u64).unwrap_or(0);
                    let total = mem.get("total_mb").and_then(Value::as_u64).unwrap_or(0);
                    let pct = mem
                        .get("used_percent")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    lines.push(format!(
                        "* **Memory**: `{used} / {total} MiB` (`{pct:.1}%`)"
                    ));
                }
                if let Some(thermals) = output.get("thermals").and_then(Value::as_array) {
                    if !thermals.is_empty() {
                        lines.push("* **Thermal Sensors**:".to_string());
                        for t in thermals.iter().take(6) {
                            let label = t.get("label").and_then(Value::as_str).unwrap_or("sensor");
                            let c = t.get("temp_celsius").and_then(Value::as_f64).unwrap_or(0.0);
                            lines.push(format!("  - `{label}`: **{c:.1}°C**"));
                        }
                    }
                }
                emit_event(&AgentEvent::Token {
                    content: lines.join("\n"),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "system_get_health".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("System health query failed: {e}"),
                });
            }
        }
        Ok(())
    }

    async fn handle_session_lock(&self) -> Result<()> {
        emit_event(&AgentEvent::Thought {
            content: "Locking graphical session via logind / hyprlock...".to_string(),
        });
        let args = json!({ "action": "lock" });
        emit_event(&AgentEvent::ToolCall {
            name: "system_session_control".to_string(),
            arguments: args.clone(),
        });
        match self.mcp.call_tool("system_session_control", args).await {
            Ok(output) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "system_session_control".to_string(),
                    output,
                    is_error: false,
                });
                emit_event(&AgentEvent::Token {
                    content: "Session locked.".to_string(),
                });
            }
            Err(e) => {
                emit_event(&AgentEvent::ToolResult {
                    name: "system_session_control".to_string(),
                    output: json!({ "error": e.to_string() }),
                    is_error: true,
                });
                emit_event(&AgentEvent::Token {
                    content: format!("Failed to lock session: {e}"),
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
                        let dur_str = dur.map_or_default(|d| format!(", {d}ms"));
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

fn is_chip_prompt(p_lower: &str) -> bool {
    let mentions_chip = p_lower.contains("isolinear chip")
        || has_word(p_lower, "chip")
        || has_word(p_lower, "chips");
    let has_action = p_lower.contains("search")
        || p_lower.contains("list")
        || p_lower.contains("find")
        || p_lower.contains("check")
        || p_lower.contains("browse")
        || p_lower.contains("show")
        || p_lower.contains("install");
    mentions_chip && has_action
}

fn extract_chip_install_target(prompt: &str) -> Option<String> {
    let tokens: Vec<&str> = prompt.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        let low = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        if matches!(low.as_str(), "chip" | "chips") {
            if let Some(next) = tokens.get(idx + 1) {
                let candidate = next
                    .trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | ',' | '.' | '?' | '!'));
                if !candidate.is_empty()
                    && !matches!(
                        candidate.to_ascii_lowercase().as_str(),
                        "for" | "named" | "called" | "from"
                    )
                {
                    return Some(candidate.to_string());
                }
                if let Some(after) = tokens.get(idx + 2) {
                    let cand2 = after.trim_matches(|c: char| {
                        matches!(c, '`' | '"' | '\'' | ',' | '.' | '?' | '!')
                    });
                    if !cand2.is_empty() {
                        return Some(cand2.to_string());
                    }
                }
            }
        }
    }
    None
}

fn extract_chip_search_query(prompt: &str) -> Option<String> {
    let low = prompt.to_ascii_lowercase();
    if let Some(idx) = low.find(" for ") {
        let rest = prompt[idx + 5..]
            .trim()
            .trim_matches(|c: char| matches!(c, '?' | '.' | '!' | '"' | '\''));
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
    }
    None
}

fn is_canvas_dismiss_prompt(p_lower: &str) -> bool {
    let has_verb = p_lower.contains("dismiss")
        || p_lower.contains("close")
        || p_lower.contains("hide")
        || p_lower.contains("clear");
    let has_target = p_lower.contains("canvas")
        || p_lower.contains("schematic")
        || p_lower.contains("panel")
        || p_lower.contains("dashboard")
        || p_lower.contains("screensaver");
    has_verb && has_target
}

fn is_canvas_list_prompt(p_lower: &str) -> bool {
    (p_lower.contains("list") || p_lower.contains("show"))
        && (p_lower.contains("canvas") || p_lower.contains("dynamic panel"))
}

fn is_canvas_schematic_prompt(p_lower: &str) -> bool {
    p_lower.contains("schematic")
        || p_lower.contains("warp core")
        || p_lower.contains("control console")
        || p_lower.contains("streaming console")
        || p_lower.contains("broadcast console")
        || p_lower.contains("studio console")
        || p_lower.contains("media console")
        || p_lower.contains("interactive console")
        || p_lower.contains("control panel")
        || p_lower.contains("audio mixer")
        || p_lower.contains("barkley")
        || (p_lower.contains("dashboard")
            && (p_lower.contains("live")
                || p_lower.contains("pull up")
                || p_lower.contains("open")
                || p_lower.contains("show")
                || p_lower.contains("create")
                || p_lower.contains("build")
                || p_lower.contains("render")))
}

fn is_theme_prompt(p_lower: &str) -> bool {
    p_lower.contains("theme")
        || p_lower.contains("wallpaper")
        || p_lower.contains("backdrop")
        || p_lower.contains("color scheme")
}

fn extract_hex_color(prompt: &str) -> Option<String> {
    for token in prompt.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '"' | '\'' | '`'));
        if let Some(hex) = cleaned.strip_prefix('#') {
            if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(cleaned.to_ascii_lowercase());
            }
        }
    }
    None
}

fn extract_intent_open_target(prompt: &str, p_lower: &str) -> Option<String> {
    let has_open_verb = has_word(p_lower, "open")
        || p_lower.contains("inspect file")
        || p_lower.contains("what kind of file")
        || p_lower.contains("identify file")
        || p_lower.contains("preview file");
    if !has_open_verb {
        return None;
    }
    for token in prompt.split_whitespace() {
        let cleaned =
            token.trim_matches(|c: char| matches!(c, ',' | ';' | '"' | '\'' | '`' | '?' | '!'));
        if cleaned.starts_with('/') || cleaned.starts_with("file://") || cleaned.starts_with("~/") {
            let expanded = cleaned.strip_prefix("~/").map_or_else(
                || cleaned.to_string(),
                |rest| {
                    std::env::var("HOME")
                        .map_or_else(|_| cleaned.to_string(), |h| format!("{h}/{rest}"))
                },
            );
            return Some(expanded);
        }
    }
    None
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

fn extract_brightness_percentage(text: &str) -> Option<f64> {
    for word in text.split_whitespace() {
        let cleaned: String = word
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(num) = cleaned.parse::<f64>() {
            if num.is_finite() {
                return Some(num.clamp(0.0, 100.0));
            }
        }
    }
    None
}

fn extract_bluetooth_device_query(prompt: &str, verb: &str) -> Option<String> {
    let lower = prompt.to_lowercase();
    let idx = lower.find(verb)?;
    let rest = prompt[idx + verb.len()..].trim();
    let cleaned = rest
        .trim_start_matches("to ")
        .trim_start_matches("from ")
        .trim_start_matches("bluetooth ")
        .trim_start_matches("my ")
        .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | '"' | '\''));
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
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
}
