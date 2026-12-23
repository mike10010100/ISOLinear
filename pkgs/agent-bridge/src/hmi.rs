//! Interactive "Barkley HMI" Canvas Action Bridge (v1.3.0).
//!
//! Allows dynamically synthesized Quickshell QML panels to invoke a strictly
//! allowlisted set of safe, reversible OS-control MCP tools (audio volume,
//! media playback, display brightness, Bluetooth, live themes, workspaces,
//! screen lock, and notifications) without ever granting QML arbitrary shell
//! execution, filesystem reads, or GUI automation access.

use crate::error::{AgentError, Result};
use crate::mcp_client::McpClient;
use crate::proposal::{record_canvas_or_theme_ledger_entry, ProposalStore};
use serde_json::{json, Value};

/// Allowlisted interactive OS-control MCP tools callable from Dynamic QML Canvas panels.
pub const ALLOWED_HMI_TOOLS: &[&str] = &[
    "audio_set_volume",
    "media_control",
    "display_set_brightness",
    "bluetooth_control",
    "theme_set",
    "canvas_render_qml",
    "canvas_pin",
    "canvas_focus",
    "canvas_dismiss",
    "canvas_undo",
    "canvas_annotate",
    "canvas_clear_annotations",
    "hyprland_dispatch",
    "notify_send",
    "systemd_restart_unit",
    "system_session_control",
];

/// Validates that a tool call originating from a Dynamic QML Canvas panel is
/// strictly within the safe interactive HMI allowlist.
pub fn validate_hmi_tool_call(tool: &str, args: &Value) -> Result<()> {
    let trimmed = tool.trim();
    if !ALLOWED_HMI_TOOLS.contains(&trimmed) {
        return Err(AgentError::InvalidRequest(format!(
            "HMI policy rejected tool '{trimmed}': Dynamic QML panels may only invoke allowlisted OS-control dials"
        )));
    }

    if !args.is_object() {
        return Err(AgentError::InvalidRequest(
            "HMI tool arguments must be a JSON object".to_string(),
        ));
    }

    // Prevent QML widgets from triggering destructive power actions (only lock is permitted)
    if trimmed == "system_session_control" {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if action != "lock" {
            return Err(AgentError::InvalidRequest(format!(
                "HMI policy rejected system_session_control action '{action}': only 'lock' is permitted from QML panels"
            )));
        }
    }

    // Prevent QML widgets from spawning arbitrary exec commands via hyprland_dispatch
    if trimmed == "hyprland_dispatch" {
        let cmd = args
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if cmd.starts_with("exec ") || cmd == "exec" {
            return Err(AgentError::InvalidRequest(
                "HMI policy rejected 'exec' via hyprland_dispatch from QML panels".to_string(),
            ));
        }
    }

    Ok(())
}

/// Validates and executes an interactive Barkley HMI control action through `sensor-array`.
pub async fn execute_hmi_action(mcp: &McpClient, tool: &str, args: Value) -> Result<Value> {
    validate_hmi_tool_call(tool, &args)?;

    let output = mcp.call_tool(tool, args.clone()).await?;
    let is_err = output
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if !is_err && matches!(tool, "theme_set" | "canvas_render_qml") {
        let target_label = output
            .get("qml_path")
            .or_else(|| output.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(tool);
        let _ = record_canvas_or_theme_ledger_entry(
            &ProposalStore::new(),
            &format!("hmi-{tool}"),
            target_label,
            vec![target_label.to_string()],
        );
    }

    if mcp.is_available() {
        let _ = mcp
            .call_tool(
                "timeline_record_event",
                json!({
                    "event_type": "hmi_action",
                    "action": format!("hmi:{tool}"),
                    "status": if is_err { "error" } else { "success" },
                    "details": { "tool": tool, "arguments": args },
                    "tags": ["barkley_hmi", "canvas"]
                }),
            )
            .await;
    }

    Ok(json!({
        "ok": !is_err,
        "tool": tool,
        "result": output,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hmi_allowlist_accepts_safe_os_dials() {
        assert!(validate_hmi_tool_call("audio_set_volume", &json!({ "volume": 0.5 })).is_ok());
        assert!(validate_hmi_tool_call("theme_set", &json!({ "preset": "warp_amber" })).is_ok());
        assert!(
            validate_hmi_tool_call("display_set_brightness", &json!({ "percentage": 75 })).is_ok()
        );
        assert!(
            validate_hmi_tool_call("media_control", &json!({ "action": "play-pause" })).is_ok()
        );
        assert!(
            validate_hmi_tool_call("hyprland_dispatch", &json!({ "command": "workspace 2" }))
                .is_ok()
        );
        assert!(
            validate_hmi_tool_call("system_session_control", &json!({ "action": "lock" })).is_ok()
        );
        assert!(validate_hmi_tool_call(
            "canvas_pin",
            &json!({ "id": "ship-core", "pinned": true })
        )
        .is_ok());
        assert!(validate_hmi_tool_call("canvas_focus", &json!({ "id": "ship-core" })).is_ok());
    }

    #[test]
    fn test_hmi_allowlist_blocks_privileged_and_escape_tools() {
        assert!(validate_hmi_tool_call("holodeck_exec", &json!({ "command": ["id"] })).is_err());
        assert!(validate_hmi_tool_call("input_act", &json!({ "action": "click" })).is_err());
        assert!(validate_hmi_tool_call("fs_read", &json!({ "path": "/etc/passwd" })).is_err());
        assert!(validate_hmi_tool_call("chip_install", &json!({ "target": "evil" })).is_err());
        assert!(validate_hmi_tool_call("os_validate_adaptive_module", &json!({})).is_err());
        assert!(
            validate_hmi_tool_call("system_session_control", &json!({ "action": "poweroff" }))
                .is_err()
        );
        assert!(
            validate_hmi_tool_call("hyprland_dispatch", &json!({ "command": "exec kitty" }))
                .is_err()
        );
        assert!(validate_hmi_tool_call("audio_set_volume", &json!("not-an-object")).is_err());
    }
}
