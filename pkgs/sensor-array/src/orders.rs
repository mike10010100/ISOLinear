//! Standing Orders — Durable, Verifier-Gated Autonomous Background Watchers (v1.7.0).
//!
//! A **Standing Order** lets an operator instruct the Ship's Computer to watch any safe,
//! read-only OS sensor (or any runtime-verified dynamic `mcp_tool` Isolinear Chip) on a
//! schedule, evaluate a deterministic condition against live tool output, stamp a verifiable
//! audit digest in Universal Memory (`timeline.db`), and fire a bounded notification, live
//! canvas annotation, spoken alert, or timeline record — without spending LLM tokens on
//! background polling.

use crate::error::{Result, SensorError};
use crate::timeline::{format_iso_timestamp, now_epoch_secs, TimelineEntry};
use crate::tools::ToolRegistry;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// Maximum number of durable Standing Orders allowed per operator state file.
pub const MAX_STANDING_ORDERS: usize = 64;

/// Minimum allowed check interval in seconds.
pub const MIN_ORDER_INTERVAL_SECS: u64 = 10;

/// Maximum allowed check/cooldown interval in seconds (24 hours).
pub const MAX_ORDER_INTERVAL_SECS: u64 = 86_400;

/// Built-in read-only Sensor Array MCP tools allowed as Standing Order checks.
pub const ALLOWED_BUILTIN_ORDER_CHECK_TOOLS: &[&str] = &[
    "system_get_health",
    "network_get_status",
    "power_get_status",
    "systemd_list_units",
    "systemd_get_unit_status",
    "audio_get_status",
    "display_get_brightness",
    "bluetooth_get_status",
    "hyprland_get_workspaces",
    "hyprland_get_windows",
    "timeline_query",
    "theme_get",
    "canvas_list_panels",
];

fn default_empty_object() -> Value {
    json!({})
}

const fn default_true() -> bool {
    true
}

fn default_urgency() -> String {
    "normal".to_string()
}

const fn default_annotate_ttl() -> u64 {
    15
}

const fn default_triage_max_turns() -> u32 {
    4
}

const fn default_interval_secs() -> u64 {
    60
}

const fn default_cooldown_secs() -> u64 {
    300
}

fn default_pending_status() -> String {
    "pending".to_string()
}

/// Deterministic check invoked on schedule by a [`StandingOrder`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OrderCheck {
    /// Invokes an allowlisted read-only built-in MCP tool or runtime-verified dynamic `mcp_tool` chip.
    McpTool {
        /// MCP tool name to execute.
        tool_name: String,
        /// JSON object arguments passed to the check tool.
        #[serde(default = "default_empty_object")]
        arguments: Value,
    },
}

/// Deterministic condition evaluated against the check tool's output.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OrderCondition {
    /// Triggers when stringified output contains `needle`.
    Contains {
        /// Substring that must be present to trigger.
        needle: String,
        /// Case-insensitive substring comparison (default: `true`).
        #[serde(default = "default_true")]
        case_insensitive: bool,
    },
    /// Triggers when stringified output does NOT contain `needle`.
    NotContains {
        /// Substring whose absence triggers the order.
        needle: String,
        /// Case-insensitive substring comparison (default: `true`).
        #[serde(default = "default_true")]
        case_insensitive: bool,
    },
    /// Triggers when the numeric value at dot-separated `path` is strictly greater than `threshold`.
    JsonNumberGt {
        /// Dot-separated JSON object key / array index path (e.g. `mem_used_percent`, `mounts.2.used_pct`).
        path: String,
        /// Numeric threshold.
        threshold: f64,
    },
    /// Triggers when the numeric value at dot-separated `path` is strictly less than `threshold`.
    JsonNumberLt {
        /// Dot-separated JSON object key / array index path (e.g. `percentage`, `mounts.0.avail_kb`).
        path: String,
        /// Numeric threshold.
        threshold: f64,
    },
    /// Triggers when the JSON array at `path` (or root value if empty) has at least one element.
    JsonArrayNonEmpty {
        /// Optional dot-separated JSON path to an array (empty string checks the root JSON value).
        #[serde(default)]
        path: String,
    },
    /// Triggers whenever the check tool returns an error.
    IsError,
}

/// Deterministic action fired when a [`StandingOrder`] condition triggers outside its cooldown window.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OrderAction {
    /// Dispatches a desktop notification via `notify_send`.
    Notify {
        /// Notification headline summary.
        summary: String,
        /// Notification body text (supports `{order_name}`, `{order_id}`, `{observation}`).
        body: String,
        /// Notification urgency (`"low"`, `"normal"`, `"critical"`).
        #[serde(default = "default_urgency")]
        urgency: String,
    },
    /// Displays a live click-through visual callout banner on the Wayland canvas via `canvas_annotate`.
    CanvasAnnotate {
        /// Short guidance caption displayed at bottom of the overlay.
        summary: String,
        /// Callout label text.
        label: String,
        /// Auto-dismiss TTL in seconds (`5..=60`, default: `15`).
        #[serde(default = "default_annotate_ttl")]
        ttl_secs: u64,
    },
    /// Speaks a concise alert aloud via offline TTS (`isolinear-agent speak`).
    Speak {
        /// Spoken message template (supports `{order_name}`, `{order_id}`, `{observation}`).
        message: String,
    },
    /// Records a structured alert event into Universal Memory (`timeline.db`) silently.
    RecordAlert {
        /// Alert message template recorded in `timeline.db`.
        message: String,
    },
    /// Runs a bounded, read-only autonomous diagnosis via `isolinear-agent run` to stage a
    /// reversible operator Approval Card via `propose_action_card` (never mutates host state).
    TriagePrompt {
        /// Short diagnosis card / notification headline (supports `{order_name}`, `{order_id}`, `{observation}`).
        title: String,
        /// Bounded diagnostic prompt sent to the Ship's Computer (supports `{order_name}`, `{order_id}`, `{observation}`).
        prompt: String,
        /// Maximum LLM turns permitted for diagnosis (`1..=6`, default: `4`).
        #[serde(default = "default_triage_max_turns")]
        max_turns: u32,
    },
}

/// Persistent specification and runtime status of a single Standing Order.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StandingOrder {
    /// Unique lowercase slug identifier (`[a-z0-9][a-z0-9_-]{0,63}`).
    pub id: String,
    /// Human-readable title displayed in the HUD and CLI.
    pub name: String,
    /// Optional concise summary of this standing order's intent.
    #[serde(default)]
    pub description: String,
    /// Whether the background scheduler actively evaluates this order.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Evaluation interval in seconds (`10..=86400`, default: `60`).
    #[serde(default = "default_interval_secs")]
    pub interval_secs: u64,
    /// Minimum seconds between successive action firings (`0..=86400`, default: `300`).
    #[serde(default = "default_cooldown_secs")]
    pub cooldown_secs: u64,
    /// Deterministic sensor check to execute.
    pub check: OrderCheck,
    /// Deterministic trigger predicate evaluated on check output.
    pub condition: OrderCondition,
    /// Deterministic action fired when triggered.
    pub action: OrderAction,
    /// Unix epoch seconds when this order was created.
    pub created_at: u64,
    /// Unix epoch seconds of the most recent check run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<u64>,
    /// Unix epoch seconds when this order most recently fired its action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_triggered_at: Option<u64>,
    /// Most recent runtime posture (`"pending"`, `"nominal"`, `"triggered"`, `"suppressed_cooldown"`, `"error"`).
    #[serde(default = "default_pending_status")]
    pub last_status: String,
    /// Concise human-readable summary of the most recent check observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_observation: Option<String>,
    /// Deterministic SHA-256 check mark digest binding the last evaluation (`sha256:<64-hex>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verifier_digest: Option<String>,
    /// Total number of times this order's action has fired.
    #[serde(default)]
    pub trigger_count: u64,
}

/// Outcome returned by evaluating a [`StandingOrder`] once.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OrderRunOutcome {
    /// Standing order slug identifier.
    pub order_id: String,
    /// Standing order display name.
    pub order_name: String,
    /// Check tool executed.
    pub check_tool: String,
    /// Whether the trigger condition evaluated to true.
    pub triggered: bool,
    /// Whether the configured action actually fired (`false` if nominal or suppressed by cooldown).
    pub action_fired: bool,
    /// True if triggered but suppressed because the cooldown window has not yet elapsed.
    pub suppressed_by_cooldown: bool,
    /// Resulting status string (`"nominal"`, `"triggered"`, `"suppressed_cooldown"`, `"error"`).
    pub status: String,
    /// Concise observation string explaining why the condition matched or did not match.
    pub observation: String,
    /// Canonical SHA-256 verifier check mark digest recorded in Universal Memory.
    pub verifier_digest: String,
    /// Unix epoch seconds of this evaluation.
    pub checked_at: u64,
    /// Optional details emitted by the fired action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_result: Option<String>,
}

/// Returns `true` if `tool_name` is permitted as a Standing Order check tool (either an
/// allowlisted read-only built-in tool or a currently runtime-verified dynamic `mcp_tool` chip).
#[must_use]
pub fn is_allowed_order_check_tool(tool_name: &str) -> bool {
    if ALLOWED_BUILTIN_ORDER_CHECK_TOOLS.contains(&tool_name) {
        return true;
    }
    isolinear_core::ChipManager::new()
        .find_verified_mcp_tool(tool_name)
        .is_some()
}

/// Validates and normalizes a [`StandingOrder`], rejecting privileged/mutating check tools
/// and malformed conditions or actions.
pub fn validate_standing_order(order: &StandingOrder) -> Result<StandingOrder> {
    let id = isolinear_core::validate_chip_id(&order.id)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
    let name = order.name.trim().to_string();
    if name.is_empty() || name.len() > 120 {
        return Err(SensorError::InvalidRequest(
            "Standing order 'name' must be 1..=120 characters".to_string(),
        ));
    }
    let description = order.description.trim().to_string();
    if description.len() > 512 {
        return Err(SensorError::InvalidRequest(
            "Standing order 'description' must be <= 512 characters".to_string(),
        ));
    }

    let check = match &order.check {
        OrderCheck::McpTool {
            tool_name,
            arguments,
        } => {
            let trimmed = tool_name.trim();
            if trimmed.is_empty() || !is_allowed_order_check_tool(trimmed) {
                return Err(SensorError::InvalidRequest(format!(
                    "Check tool '{trimmed}' is not allowed for Standing Orders; use a read-only built-in sensor tool or a runtime-verified dynamic mcp_tool chip"
                )));
            }
            if !arguments.is_object() {
                return Err(SensorError::InvalidRequest(
                    "Standing order check 'arguments' must be a JSON object".to_string(),
                ));
            }
            OrderCheck::McpTool {
                tool_name: trimmed.to_string(),
                arguments: arguments.clone(),
            }
        }
    };

    let condition = validate_order_condition(&order.condition)?;
    let action = validate_order_action(&order.action)?;

    Ok(StandingOrder {
        id,
        name,
        description,
        enabled: order.enabled,
        interval_secs: order
            .interval_secs
            .clamp(MIN_ORDER_INTERVAL_SECS, MAX_ORDER_INTERVAL_SECS),
        cooldown_secs: order.cooldown_secs.min(MAX_ORDER_INTERVAL_SECS),
        check,
        condition,
        action,
        created_at: order.created_at,
        last_checked_at: order.last_checked_at,
        last_triggered_at: order.last_triggered_at,
        last_status: if order.last_status.trim().is_empty() {
            default_pending_status()
        } else {
            order.last_status.clone()
        },
        last_observation: order.last_observation.clone(),
        last_verifier_digest: order.last_verifier_digest.clone(),
        trigger_count: order.trigger_count,
    })
}

fn validate_order_condition(cond: &OrderCondition) -> Result<OrderCondition> {
    match cond {
        OrderCondition::Contains {
            needle,
            case_insensitive,
        } => {
            let n = needle.trim();
            if n.is_empty() || n.len() > 256 {
                return Err(SensorError::InvalidRequest(
                    "Condition 'needle' must be 1..=256 characters".to_string(),
                ));
            }
            Ok(OrderCondition::Contains {
                needle: n.to_string(),
                case_insensitive: *case_insensitive,
            })
        }
        OrderCondition::NotContains {
            needle,
            case_insensitive,
        } => {
            let n = needle.trim();
            if n.is_empty() || n.len() > 256 {
                return Err(SensorError::InvalidRequest(
                    "Condition 'needle' must be 1..=256 characters".to_string(),
                ));
            }
            Ok(OrderCondition::NotContains {
                needle: n.to_string(),
                case_insensitive: *case_insensitive,
            })
        }
        OrderCondition::JsonNumberGt { path, threshold } => {
            let p = path.trim();
            if p.is_empty() || p.len() > 160 || !threshold.is_finite() {
                return Err(SensorError::InvalidRequest(
                    "Condition 'json_number_gt' requires a non-empty path and finite threshold"
                        .to_string(),
                ));
            }
            Ok(OrderCondition::JsonNumberGt {
                path: p.to_string(),
                threshold: *threshold,
            })
        }
        OrderCondition::JsonNumberLt { path, threshold } => {
            let p = path.trim();
            if p.is_empty() || p.len() > 160 || !threshold.is_finite() {
                return Err(SensorError::InvalidRequest(
                    "Condition 'json_number_lt' requires a non-empty path and finite threshold"
                        .to_string(),
                ));
            }
            Ok(OrderCondition::JsonNumberLt {
                path: p.to_string(),
                threshold: *threshold,
            })
        }
        OrderCondition::JsonArrayNonEmpty { path } => {
            let p = path.trim();
            if p.len() > 160 {
                return Err(SensorError::InvalidRequest(
                    "Condition 'path' must be <= 160 characters".to_string(),
                ));
            }
            Ok(OrderCondition::JsonArrayNonEmpty {
                path: p.to_string(),
            })
        }
        OrderCondition::IsError => Ok(OrderCondition::IsError),
    }
}

fn validate_order_action(action: &OrderAction) -> Result<OrderAction> {
    match action {
        OrderAction::Notify {
            summary,
            body,
            urgency,
        } => {
            let s = summary.trim();
            let b = body.trim();
            if s.is_empty() || s.len() > 160 || b.is_empty() || b.len() > 512 {
                return Err(SensorError::InvalidRequest(
                    "Notify action requires non-empty summary (<=160) and body (<=512)".to_string(),
                ));
            }
            let u = match urgency.trim().to_ascii_lowercase().as_str() {
                "low" => "low",
                "critical" => "critical",
                _ => "normal",
            };
            Ok(OrderAction::Notify {
                summary: s.to_string(),
                body: b.to_string(),
                urgency: u.to_string(),
            })
        }
        OrderAction::CanvasAnnotate {
            summary,
            label,
            ttl_secs,
        } => {
            let s = summary.trim();
            let l = label.trim();
            if s.is_empty() || s.len() > 200 || l.is_empty() || l.len() > 120 {
                return Err(SensorError::InvalidRequest(
                    "CanvasAnnotate action requires non-empty summary (<=200) and label (<=120)"
                        .to_string(),
                ));
            }
            Ok(OrderAction::CanvasAnnotate {
                summary: s.to_string(),
                label: l.to_string(),
                ttl_secs: (*ttl_secs).clamp(5, 60),
            })
        }
        OrderAction::Speak { message } => {
            let m = message.trim();
            if m.is_empty() || m.len() > 300 {
                return Err(SensorError::InvalidRequest(
                    "Speak action requires message of 1..=300 characters".to_string(),
                ));
            }
            Ok(OrderAction::Speak {
                message: m.to_string(),
            })
        }
        OrderAction::RecordAlert { message } => {
            let m = message.trim();
            if m.is_empty() || m.len() > 400 {
                return Err(SensorError::InvalidRequest(
                    "RecordAlert action requires message of 1..=400 characters".to_string(),
                ));
            }
            Ok(OrderAction::RecordAlert {
                message: m.to_string(),
            })
        }
        OrderAction::TriagePrompt {
            title,
            prompt,
            max_turns,
        } => {
            let t = title.trim();
            let p = prompt.trim();
            if t.is_empty() || t.len() > 120 || p.is_empty() || p.len() > 512 {
                return Err(SensorError::InvalidRequest(
                    "TriagePrompt action requires non-empty title (<=120) and prompt (<=512)"
                        .to_string(),
                ));
            }
            Ok(OrderAction::TriagePrompt {
                title: t.to_string(),
                prompt: p.to_string(),
                max_turns: (*max_turns).clamp(1, 6),
            })
        }
    }
}

/// Resolves a dot-separated JSON object key / array index path (e.g. `mounts.2.used_pct`).
#[must_use]
pub fn resolve_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        return Some(root);
    }
    let mut cur = root;
    for segment in trimmed.split('.') {
        if segment.is_empty() {
            continue;
        }
        match cur {
            Value::Object(map) => {
                cur = map.get(segment)?;
            }
            Value::Array(items) => {
                let idx: usize = segment.parse().ok()?;
                cur = items.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur)
}

fn json_value_as_f64(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn evaluate_numeric_condition(
    parsed_json: Option<&Value>,
    path: &str,
    threshold: f64,
    greater_than: bool,
) -> (bool, String) {
    let op = if greater_than { ">" } else { "<" };
    let Some(json_val) = parsed_json else {
        return (
            false,
            format!("check output is not JSON (cannot evaluate {path} {op} {threshold})"),
        );
    };
    let Some(num) = resolve_json_path(json_val, path).and_then(json_value_as_f64) else {
        return (
            false,
            format!("numeric JSON path '{path}' missing or non-numeric"),
        );
    };
    let triggered = if greater_than {
        num > threshold
    } else {
        num < threshold
    };
    let obs = if greater_than {
        if triggered {
            format!("{path} = {num} exceeded threshold > {threshold}")
        } else {
            format!("{path} = {num} within threshold <= {threshold}")
        }
    } else if triggered {
        format!("{path} = {num} dropped below threshold < {threshold}")
    } else {
        format!("{path} = {num} within threshold >= {threshold}")
    };
    (triggered, obs)
}

/// Deterministically evaluates an [`OrderCondition`] against raw tool output text,
/// optional parsed JSON payload, and error status.
///
/// Returns `(triggered, human_readable_observation)`.
#[must_use]
pub fn evaluate_condition(
    condition: &OrderCondition,
    raw_text: &str,
    parsed_json: Option<&Value>,
    is_error: bool,
) -> (bool, String) {
    match condition {
        OrderCondition::IsError => {
            if is_error {
                (true, "check tool returned error status".to_string())
            } else {
                (false, "check tool succeeded without error".to_string())
            }
        }
        OrderCondition::Contains {
            needle,
            case_insensitive,
        } => {
            let matched = if *case_insensitive {
                raw_text
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            } else {
                raw_text.contains(needle.as_str())
            };
            let obs = if matched {
                format!("output matched substring '{needle}'")
            } else {
                format!("output did not contain '{needle}'")
            };
            (matched, obs)
        }
        OrderCondition::NotContains {
            needle,
            case_insensitive,
        } => {
            let present = if *case_insensitive {
                raw_text
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            } else {
                raw_text.contains(needle.as_str())
            };
            let triggered = !present;
            let obs = if triggered {
                format!("required substring '{needle}' absent from output")
            } else {
                format!("expected substring '{needle}' present")
            };
            (triggered, obs)
        }
        OrderCondition::JsonNumberGt { path, threshold } => {
            evaluate_numeric_condition(parsed_json, path, *threshold, true)
        }
        OrderCondition::JsonNumberLt { path, threshold } => {
            evaluate_numeric_condition(parsed_json, path, *threshold, false)
        }
        OrderCondition::JsonArrayNonEmpty { path } => {
            let Some(json_val) = parsed_json else {
                return (
                    false,
                    "check output is not JSON (cannot evaluate array length)".to_string(),
                );
            };
            let target = resolve_json_path(json_val, path);
            let label = if path.is_empty() { "<root>" } else { path };
            match target.and_then(Value::as_array) {
                Some(arr) if !arr.is_empty() => (
                    true,
                    format!("JSON array '{label}' is non-empty ({} items)", arr.len()),
                ),
                Some(_) => (false, format!("JSON array '{label}' is empty")),
                None => (false, format!("JSON path '{label}' is not an array")),
            }
        }
    }
}

/// Computes the canonical SHA-256 verifier check mark digest for a Standing Order evaluation.
#[must_use]
pub fn compute_order_check_digest(
    order_id: &str,
    check_tool: &str,
    triggered: bool,
    observation: &str,
    checked_at: u64,
) -> String {
    let preimage = format!(
        "isolinear-order-check-v1\n{order_id}\n{check_tool}\n{triggered}\n{observation}\n{checked_at}\n"
    );
    isolinear_core::format_integrity(preimage.as_bytes())
}

#[allow(clippy::literal_string_with_formatting_args)]
fn expand_template(template: &str, order: &StandingOrder, observation: &str) -> String {
    template
        .replace("{order_name}", &order.name)
        .replace("{order_id}", &order.id)
        .replace("{observation}", observation)
}

/// Atomic file-backed persistence store for durable Standing Orders (`orders.json`).
#[derive(Debug, Clone)]
pub struct OrderStore {
    path: PathBuf,
}

impl Default for OrderStore {
    fn default() -> Self {
        Self::new()
    }
}

impl OrderStore {
    /// Resolves the default Standing Orders state file from `$ISOLINEAR_ORDERS_FILE` or
    /// `$XDG_STATE_HOME/isolinear/orders.json`.
    #[must_use]
    pub fn new() -> Self {
        let path = std::env::var("ISOLINEAR_ORDERS_FILE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(
                || default_xdg_state_dir().join("isolinear/orders.json"),
                PathBuf::from,
            );
        Self { path }
    }

    /// Creates an [`OrderStore`] backed by an explicit file path (ideal for tests).
    #[must_use]
    pub const fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the filesystem path of this store's JSON persistence file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads all persisted Standing Orders (returning an empty vector if not yet created).
    #[must_use]
    pub fn load(&self) -> Vec<StandingOrder> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<StandingOrder>>(&text).unwrap_or_default()
    }

    /// Persists the complete Standing Order list atomically via temp-file rename.
    pub fn save(&self, orders: &[StandingOrder]) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                SensorError::ServiceUnavailable(format!(
                    "Failed to create Standing Orders directory '{}': {e}",
                    parent.display()
                ))
            })?;
        }
        let body = serde_json::to_string_pretty(orders)?;
        let tmp_path = self.path.with_extension("json.tmp");
        std::fs::write(&tmp_path, body).map_err(|e| {
            SensorError::ServiceUnavailable(format!(
                "Failed writing Standing Orders temp file '{}': {e}",
                tmp_path.display()
            ))
        })?;
        std::fs::rename(&tmp_path, &self.path).map_err(|e| {
            SensorError::ServiceUnavailable(format!(
                "Failed committing Standing Orders file '{}': {e}",
                self.path.display()
            ))
        })?;
        Ok(())
    }

    /// Inserts or replaces a validated [`StandingOrder`] by `id`.
    pub fn upsert(&self, order: &StandingOrder) -> Result<StandingOrder> {
        let valid = validate_standing_order(order)?;
        let mut orders = self.load();
        if let Some(existing) = orders.iter_mut().find(|o| o.id == valid.id) {
            *existing = valid.clone();
        } else {
            if orders.len() >= MAX_STANDING_ORDERS {
                return Err(SensorError::InvalidRequest(format!(
                    "Maximum Standing Order limit ({MAX_STANDING_ORDERS}) reached; delete unused orders first"
                )));
            }
            orders.push(valid.clone());
        }
        orders.sort_by(|a, b| a.id.cmp(&b.id));
        self.save(&orders)?;
        Ok(valid)
    }

    /// Fetches a single Standing Order by slug `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<StandingOrder> {
        self.load().into_iter().find(|o| o.id == id)
    }

    /// Enables or disables an existing Standing Order by slug `id`.
    pub fn toggle(&self, id: &str, enabled: bool) -> Result<StandingOrder> {
        let mut orders = self.load();
        let Some(order) = orders.iter_mut().find(|o| o.id == id) else {
            return Err(SensorError::InvalidRequest(format!(
                "Standing order '{id}' not found"
            )));
        };
        order.enabled = enabled;
        let updated = order.clone();
        self.save(&orders)?;
        Ok(updated)
    }

    /// Deletes a Standing Order by slug `id`, returning `true` if one existed.
    pub fn delete(&self, id: &str) -> Result<bool> {
        let mut orders = self.load();
        let before = orders.len();
        orders.retain(|o| o.id != id);
        if orders.len() == before {
            return Ok(false);
        }
        self.save(&orders)?;
        Ok(true)
    }

    /// Returns `(active_enabled_count, currently_triggered_count)` for HUD telemetry pills.
    #[must_use]
    pub fn summary_counts(&self) -> (usize, usize) {
        let orders = self.load();
        let active = orders.iter().filter(|o| o.enabled).count();
        let triggered = orders
            .iter()
            .filter(|o| o.enabled && matches!(o.last_status.as_str(), "triggered" | "error"))
            .count();
        (active, triggered)
    }
}

fn default_xdg_state_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".local/state");
        }
    }
    PathBuf::from("/tmp")
}

/// Evaluates a single Standing Order once against live Sensor Array tools.
///
/// Updates persisted state, stamps a verifier check digest into Universal Memory
/// (`timeline.db`), and fires its configured action if triggered outside cooldown.
#[allow(clippy::too_many_lines)]
pub async fn evaluate_standing_order(
    registry: &ToolRegistry,
    store: &OrderStore,
    order_id: &str,
    bypass_cooldown: bool,
) -> Result<OrderRunOutcome> {
    let mut orders = store.load();
    let Some(pos) = orders.iter().position(|o| o.id == order_id) else {
        return Err(SensorError::InvalidRequest(format!(
            "Standing order '{order_id}' not found"
        )));
    };
    let mut order = orders[pos].clone();
    let now = now_epoch_secs();

    let OrderCheck::McpTool {
        ref tool_name,
        ref arguments,
    } = order.check;
    let check_tool = tool_name.clone();
    let check_args = arguments.clone();

    if !is_allowed_order_check_tool(&check_tool) {
        let obs = format!(
            "Check tool '{check_tool}' is no longer allowlisted or runtime-verified (tampered or removed)"
        );
        let digest = compute_order_check_digest(&order.id, &check_tool, false, &obs, now);
        order.last_checked_at = Some(now);
        order.last_status = "error".to_string();
        order.last_observation = Some(obs.clone());
        order.last_verifier_digest = Some(digest.clone());
        orders[pos] = order.clone();
        let _ = store.save(&orders);
        return Ok(OrderRunOutcome {
            order_id: order.id,
            order_name: order.name,
            check_tool,
            triggered: false,
            action_fired: false,
            suppressed_by_cooldown: false,
            status: "error".to_string(),
            observation: obs,
            verifier_digest: digest,
            checked_at: now,
            action_result: None,
        });
    }

    let call_res = Box::pin(registry.call_tool(&check_tool, check_args)).await;
    let (raw_text, is_error) = match call_res {
        Ok(res) => {
            let text = res.content.first().map_or_default(|c| c.text.clone());
            (text, res.is_error)
        }
        Err(e) => (e.to_string(), true),
    };
    let parsed_json = serde_json::from_str::<Value>(raw_text.trim()).ok();
    let (triggered, observation) =
        evaluate_condition(&order.condition, &raw_text, parsed_json.as_ref(), is_error);
    let verifier_digest =
        compute_order_check_digest(&order.id, &check_tool, triggered, &observation, now);

    let mut action_fired = false;
    let mut suppressed_by_cooldown = false;
    let mut action_result = None;
    let status: String;

    if triggered {
        let in_cooldown = !bypass_cooldown
            && order.cooldown_secs > 0
            && order
                .last_triggered_at
                .is_some_and(|prev| now.saturating_sub(prev) < order.cooldown_secs);
        if in_cooldown {
            suppressed_by_cooldown = true;
            status = "suppressed_cooldown".to_string();
        } else {
            let res_msg = fire_order_action(registry, &order, &observation).await;
            action_fired = true;
            action_result = Some(res_msg.clone());
            order.last_triggered_at = Some(now);
            order.trigger_count = order.trigger_count.saturating_add(1);
            status = "triggered".to_string();
            record_order_timeline_event(
                registry,
                &order,
                &check_tool,
                &observation,
                &verifier_digest,
                &res_msg,
                now,
            );
        }
    } else if is_error {
        status = "error".to_string();
    } else {
        status = "nominal".to_string();
    }

    order.last_checked_at = Some(now);
    order.last_status.clone_from(&status);
    order.last_observation = Some(observation.clone());
    order.last_verifier_digest = Some(verifier_digest.clone());

    // Re-load right before saving so concurrent edits to other orders are not overwritten.
    let mut latest = store.load();
    if let Some(slot) = latest.iter_mut().find(|o| o.id == order.id) {
        *slot = order.clone();
        let _ = store.save(&latest);
    }

    Ok(OrderRunOutcome {
        order_id: order.id,
        order_name: order.name,
        check_tool,
        triggered,
        action_fired,
        suppressed_by_cooldown,
        status,
        observation,
        verifier_digest,
        checked_at: now,
        action_result,
    })
}

#[allow(clippy::too_many_lines)]
async fn fire_order_action(
    registry: &ToolRegistry,
    order: &StandingOrder,
    observation: &str,
) -> String {
    match &order.action {
        OrderAction::Notify {
            summary,
            body,
            urgency,
        } => {
            let s = expand_template(summary, order, observation);
            let b = expand_template(body, order, observation);
            match Box::pin(registry.call_tool(
                "notify_send",
                json!({ "summary": s, "body": b, "urgency": urgency }),
            ))
            .await
            {
                Ok(_) => format!("notify_send dispatched: {s}"),
                Err(e) => format!("notify_send fallback (unavailable: {e}): {s} — {b}"),
            }
        }
        OrderAction::CanvasAnnotate {
            summary,
            label,
            ttl_secs,
        } => {
            let s = expand_template(summary, order, observation);
            let l = expand_template(label, order, observation);
            match Box::pin(registry.call_tool(
                "canvas_annotate",
                json!({
                    "summary": s,
                    "ttl_secs": ttl_secs,
                    "annotations": [{
                        "kind": "callout",
                        "x": 96,
                        "y": 84,
                        "label": l,
                        "color": "#f5a623"
                    }]
                }),
            ))
            .await
            {
                Ok(_) => format!("canvas_annotate rendered: {l}"),
                Err(e) => format!("canvas_annotate failed: {e}"),
            }
        }
        OrderAction::Speak { message } => {
            let msg = expand_template(message, order, observation);
            let spawned = tokio::process::Command::new("isolinear-agent")
                .args(["speak", "--text", &msg])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            match spawned {
                Ok(_) => format!("speak dispatched: {msg}"),
                Err(e) => format!("speak unavailable ({e}): {msg}"),
            }
        }
        OrderAction::RecordAlert { message } => {
            let msg = expand_template(message, order, observation);
            format!("timeline alert recorded: {msg}")
        }
        OrderAction::TriagePrompt {
            title,
            prompt,
            max_turns,
        } => {
            let t = expand_template(title, order, observation);
            let p = expand_template(prompt, order, observation);
            let turns = (*max_turns).clamp(1, 6);
            let guarded_prompt = format!(
                "AUTONOMOUS STANDING ORDER TRIAGE ({} — {t}): {p}\n\
                 Live Observation: {observation}\n\
                 SAFETY POLICY: Diagnose using ONLY read-only sensor tools and stage a single reversible Approval Card via `propose_action_card` summarizing root cause and safe remediation. NEVER mutate host configs, restart units, or execute privileged actions without operator approval.",
                order.id
            );

            let _ = Box::pin(registry.call_tool(
                "notify_send",
                json!({
                    "summary": format!("Standing Order Triage: {t}"),
                    "body": format!("{observation} — Autonomous diagnosis running; check HUD for Approval Card."),
                    "urgency": "normal"
                }),
            ))
            .await;

            let skip_spawn = std::env::var("ISOLINEAR_NO_TRIAGE_SPAWN")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            if skip_spawn {
                return format!("triage_prompt staged (spawn suppressed, max_turns={turns}): {t}");
            }

            let spawned = tokio::process::Command::new("isolinear-agent")
                .args(["run", "--prompt", &guarded_prompt])
                .env("ISOLINEAR_MAX_TURNS", turns.to_string())
                .env("ISOLINEAR_NO_SPEECH", "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            match spawned {
                Ok(_) => format!("triage_prompt dispatched (max_turns={turns}): {t}"),
                Err(e) => format!("triage_prompt unavailable ({e}): {t}"),
            }
        }
    }
}

fn record_order_timeline_event(
    registry: &ToolRegistry,
    order: &StandingOrder,
    check_tool: &str,
    observation: &str,
    verifier_digest: &str,
    action_result: &str,
    now: u64,
) {
    let _ = registry.timeline().record_event(&TimelineEntry {
        id: None,
        timestamp: now,
        iso_timestamp: format_iso_timestamp(now),
        event_type: "standing_order_triggered".to_string(),
        source: "sensor-array".to_string(),
        action: format!("standing_order:{}", order.id),
        status: "warning".to_string(),
        duration_ms: None,
        details: json!({
            "order_id": order.id,
            "order_name": order.name,
            "check_tool": check_tool,
            "observation": observation,
            "verifier_digest": verifier_digest,
            "action_result": action_result,
            "trigger_count": order.trigger_count,
        }),
        tags: vec!["standing_orders".to_string(), "verifier".to_string()],
    });
}

/// Spawns a lightweight background Tokio scheduler evaluating due enabled Standing Orders
/// every 5 seconds until `cancel` is triggered.
#[must_use]
pub fn spawn_standing_orders_scheduler(
    registry: Arc<ToolRegistry>,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(5));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        info!("Started ISOLinear Standing Orders background scheduler (5s tick)");

        loop {
            tokio::select! {
                () = cancel.cancelled() => {
                    info!("Standing Orders background scheduler shutting down");
                    break;
                }
                _ = ticker.tick() => {
                    let store = OrderStore::new();
                    let now = now_epoch_secs();
                    let due_ids: Vec<String> = store
                        .load()
                        .into_iter()
                        .filter(|o| {
                            o.enabled
                                && o.last_checked_at
                                    .is_none_or(|prev| now.saturating_sub(prev) >= o.interval_secs)
                        })
                        .map(|o| o.id)
                        .collect();

                    for order_id in due_ids {
                        if cancel.is_cancelled() {
                            break;
                        }
                        match evaluate_standing_order(&registry, &store, &order_id, false).await {
                            Ok(outcome) => {
                                if outcome.action_fired {
                                    info!(
                                        order_id = %outcome.order_id,
                                        observation = %outcome.observation,
                                        "Standing order triggered and fired action"
                                    );
                                } else {
                                    debug!(
                                        order_id = %outcome.order_id,
                                        status = %outcome.status,
                                        "Standing order evaluated"
                                    );
                                }
                            }
                            Err(e) => {
                                warn!(order_id = %order_id, error = %e, "Standing order evaluation failed");
                            }
                        }
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_order_check_allowlist_and_mutating_tool_rejection() {
        for safe in [
            "system_get_health",
            "network_get_status",
            "power_get_status",
            "systemd_list_units",
            "audio_get_status",
            "timeline_query",
        ] {
            assert!(
                is_allowed_order_check_tool(safe),
                "Expected safe read-only tool '{safe}' to be allowed"
            );
        }

        for unsafe_tool in [
            "holodeck_exec",
            "input_act",
            "system_session_control",
            "systemd_restart_unit",
            "chip_create",
            "orders_create",
            "theme_set",
        ] {
            assert!(
                !is_allowed_order_check_tool(unsafe_tool),
                "Expected privileged/mutating tool '{unsafe_tool}' to be blocked"
            );
        }
    }

    #[test]
    fn test_evaluate_all_six_deterministic_conditions() {
        let sample = json!({
            "mem_used_percent": 87.5,
            "battery": 18,
            "mounts": [
                { "target": "/", "used_pct": 12 },
                { "target": "/nix/store", "used_pct": 84 }
            ],
            "failed_units": ["demo.service"],
            "empty_list": []
        });
        let raw = sample.to_string();

        // 1. Contains
        let (hit, _) = evaluate_condition(
            &OrderCondition::Contains {
                needle: "DEMO.SERVICE".to_string(),
                case_insensitive: true,
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(hit);

        // 2. NotContains
        let (hit_nc, _) = evaluate_condition(
            &OrderCondition::NotContains {
                needle: "healthy-token".to_string(),
                case_insensitive: true,
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(hit_nc);

        // 3. JsonNumberGt (nested array index path!)
        let (gt_matched, obs_gt) = evaluate_condition(
            &OrderCondition::JsonNumberGt {
                path: "mounts.1.used_pct".to_string(),
                threshold: 80.0,
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(gt_matched, "Expected mounts.1.used_pct > 80: {obs_gt}");
        let (gt_missed, _) = evaluate_condition(
            &OrderCondition::JsonNumberGt {
                path: "mounts.0.used_pct".to_string(),
                threshold: 80.0,
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(!gt_missed);

        // 4. JsonNumberLt
        let (lt_matched, _) = evaluate_condition(
            &OrderCondition::JsonNumberLt {
                path: "battery".to_string(),
                threshold: 20.0,
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(lt_matched);

        // 5. JsonArrayNonEmpty
        let (array_matched, _) = evaluate_condition(
            &OrderCondition::JsonArrayNonEmpty {
                path: "failed_units".to_string(),
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(array_matched);
        let (array_missed, _) = evaluate_condition(
            &OrderCondition::JsonArrayNonEmpty {
                path: "empty_list".to_string(),
            },
            &raw,
            Some(&sample),
            false,
        );
        assert!(!array_missed);

        // 6. IsError
        let (error_matched, _) = evaluate_condition(&OrderCondition::IsError, "boom", None, true);
        assert!(error_matched);
        let (error_missed, _) =
            evaluate_condition(&OrderCondition::IsError, &raw, Some(&sample), false);
        assert!(!error_missed);
    }

    #[test]
    fn test_order_store_persistence_toggle_delete_and_validation(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let store = OrderStore::with_path(tmp.path().join("orders.json"));

        let bad_order = StandingOrder {
            id: "evil-order".to_string(),
            name: "Evil Order".to_string(),
            description: "Should fail".to_string(),
            enabled: true,
            interval_secs: 30,
            cooldown_secs: 60,
            check: OrderCheck::McpTool {
                tool_name: "holodeck_exec".to_string(),
                arguments: json!({}),
            },
            condition: OrderCondition::IsError,
            action: OrderAction::RecordAlert {
                message: "nope".to_string(),
            },
            created_at: 1_700_000_000,
            last_checked_at: None,
            last_triggered_at: None,
            last_status: "pending".to_string(),
            last_observation: None,
            last_verifier_digest: None,
            trigger_count: 0,
        };
        assert!(store.upsert(&bad_order).is_err());

        let valid = StandingOrder {
            id: "ram-watch".to_string(),
            name: "High RAM Watch".to_string(),
            description: "Alert when RAM exceeds 85%".to_string(),
            enabled: true,
            interval_secs: 3, // clamped to 10
            cooldown_secs: 120,
            check: OrderCheck::McpTool {
                tool_name: "system_get_health".to_string(),
                arguments: json!({}),
            },
            condition: OrderCondition::JsonNumberGt {
                path: "memory.used_percent".to_string(),
                threshold: 85.0,
            },
            action: OrderAction::Notify {
                summary: "High Memory".to_string(),
                body: "{order_name}: {observation}".to_string(),
                urgency: "normal".to_string(),
            },
            created_at: 1_700_000_000,
            last_checked_at: None,
            last_triggered_at: None,
            last_status: "pending".to_string(),
            last_observation: None,
            last_verifier_digest: None,
            trigger_count: 0,
        };
        let saved = store.upsert(&valid)?;
        assert_eq!(saved.interval_secs, MIN_ORDER_INTERVAL_SECS);
        assert_eq!(store.summary_counts(), (1, 0));

        let disabled = store.toggle("ram-watch", false)?;
        assert!(!disabled.enabled);
        assert_eq!(store.summary_counts(), (0, 0));

        assert!(store.delete("ram-watch")?);
        assert!(!store.delete("ram-watch")?);
        assert_eq!(store.load(), Vec::new());
        Ok(())
    }

    #[test]
    fn test_triage_prompt_action_validation_and_clamping(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let store = OrderStore::with_path(tmp.path().join("orders.json"));

        let triage = StandingOrder {
            id: "self-heal-watch".to_string(),
            name: "Self-Healing Triage".to_string(),
            description: "Stage an approval card when anomalies trigger".to_string(),
            enabled: true,
            interval_secs: 60,
            cooldown_secs: 300,
            check: OrderCheck::McpTool {
                tool_name: "system_get_health".to_string(),
                arguments: json!({}),
            },
            condition: OrderCondition::JsonNumberGt {
                path: "memory.used_percent".to_string(),
                threshold: 90.0,
            },
            action: OrderAction::TriagePrompt {
                title: "High Memory Triage".to_string(),
                prompt: "Inspect top memory consumers for {order_name} ({observation}) and stage a safe proposal card.".to_string(),
                max_turns: 25, // clamped to 6
            },
            created_at: 1_700_000_000,
            last_checked_at: None,
            last_triggered_at: None,
            last_status: "pending".to_string(),
            last_observation: None,
            last_verifier_digest: None,
            trigger_count: 0,
        };
        let saved_triage = store.upsert(&triage)?;
        assert_eq!(
            saved_triage.action,
            OrderAction::TriagePrompt {
                title: "High Memory Triage".to_string(),
                prompt: "Inspect top memory consumers for {order_name} ({observation}) and stage a safe proposal card.".to_string(),
                max_turns: 6,
            }
        );

        let mut bad_triage = triage;
        bad_triage.action = OrderAction::TriagePrompt {
            title: String::new(),
            prompt: "missing title".to_string(),
            max_turns: 4,
        };
        assert!(store.upsert(&bad_triage).is_err());

        Ok(())
    }
}
