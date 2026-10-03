//! High-speed telemetry collector for the Ambient HUD header bar.

use crate::error::Result;
use crate::mcp_client::McpClient;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Compact summary of system status for the HUD top bar.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HudTelemetry {
    /// Active network connectivity state ("full", "limited", "none", etc.).
    pub network_state: String,
    /// Primary interface name (e.g. "enp1s0", "wlan0").
    pub interface: Option<String>,
    /// Primary IPv4 address with CIDR (e.g. "192.168.86.51/24").
    pub ip_address: Option<String>,
    /// Battery level percentage (0.0 to 100.0) if present.
    pub battery_percentage: Option<f64>,
    /// Whether AC power is connected.
    pub ac_online: Option<bool>,
    /// Output audio volume (0.0 to 1.5).
    pub audio_volume: Option<f64>,
    /// Output audio muted state.
    pub audio_muted: Option<bool>,
    /// Active Hyprland workspace ID.
    pub active_workspace: Option<i64>,
}

/// Gathers compact telemetry for the HUD bar via MCP.
pub async fn query_hud_telemetry(mcp: &McpClient) -> Result<HudTelemetry> {
    let mut network_state = "unknown".to_string();
    let mut interface = None;
    let mut ip_address = None;
    let mut battery_percentage = None;
    let mut ac_online = None;
    let mut audio_volume = None;
    let mut audio_muted = None;
    let mut active_workspace = None;

    // 1. Query network status
    if let Ok(net) = mcp
        .call_tool("network_get_status", serde_json::json!({}))
        .await
    {
        if let Some(state) = net.get("state").and_then(|s| s.as_str()) {
            network_state = state.to_string();
        }
        if let Some(devices) = net.get("devices").and_then(|d| d.as_array()) {
            for dev in devices {
                if dev.get("state").and_then(|s| s.as_str()) == Some("activated") {
                    interface = dev
                        .get("interface")
                        .and_then(|i| i.as_str())
                        .map(ToString::to_string);
                    if let Some(ips) = dev.get("ip4_addresses").and_then(|a| a.as_array()) {
                        if let Some(first_ip) = ips.first().and_then(|ip| ip.as_str()) {
                            ip_address = Some(first_ip.to_string());
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2. Query power status
    if let Ok(power) = mcp
        .call_tool("power_get_status", serde_json::json!({}))
        .await
    {
        ac_online = power
            .get("on_battery")
            .and_then(Value::as_bool)
            .map(|on_bat| !on_bat);
        if let Some(devices) = power.get("devices").and_then(|d| d.as_array()) {
            for dev in devices {
                if dev.get("device_type").and_then(|t| t.as_str()) == Some("battery") {
                    battery_percentage = dev.get("percentage").and_then(Value::as_f64);
                    break;
                }
            }
        }
    }

    // 3. Query audio status
    if let Ok(audio) = mcp
        .call_tool("audio_get_status", serde_json::json!({}))
        .await
    {
        audio_volume = audio.get("sink_volume").and_then(Value::as_f64);
        audio_muted = audio.get("sink_muted").and_then(Value::as_bool);
    }

    // 4. Query active Hyprland workspace
    if let Ok(ws_list) = mcp
        .call_tool("hyprland_get_workspaces", serde_json::json!({}))
        .await
    {
        if let Some(arr) = ws_list.as_array() {
            // Find active/focused workspace; fallback to first workspace if not identified
            let active = arr
                .iter()
                .find(|w| w.get("is_active").and_then(Value::as_bool).unwrap_or(false))
                .or_else(|| arr.first());

            if let Some(ws) = active {
                active_workspace = ws.get("id").and_then(Value::as_i64);
            }
        }
    }

    Ok(HudTelemetry {
        network_state,
        interface,
        ip_address,
        battery_percentage,
        ac_online,
        audio_volume,
        audio_muted,
        active_workspace,
    })
}
