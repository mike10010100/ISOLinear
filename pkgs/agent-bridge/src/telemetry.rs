//! High-speed telemetry collector and Proactive "Yellow Alert" detector for the Ambient HUD header bar.

use crate::error::Result;
use crate::mcp_client::McpClient;
use crate::proposal::{now_epoch_secs, PendingProposal, ProposalStore};
use crate::session::SessionStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Compact summary of system status and alert posture for the HUD top bar.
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
    /// Primary display backlight brightness percentage (`0.0..=100.0`), if controllable.
    #[serde(default)]
    pub brightness_percentage: Option<f64>,
    /// Number of currently connected Bluetooth peripherals.
    #[serde(default)]
    pub bluetooth_connected: u32,
    /// Active Hyprland workspace ID.
    pub active_workspace: Option<i64>,
    /// 1-minute CPU load average from `/proc/loadavg`.
    #[serde(default)]
    pub cpu_load_1m: Option<f64>,
    /// Physical memory usage percentage (`0.0..=100.0`).
    #[serde(default)]
    pub mem_used_percent: Option<f64>,
    /// Physical memory currently used in MiB.
    #[serde(default)]
    pub mem_used_mb: Option<u64>,
    /// Total physical memory in MiB.
    #[serde(default)]
    pub mem_total_mb: Option<u64>,
    /// Highest kernel thermal reading in degrees Celsius, if available.
    #[serde(default)]
    pub max_temp_c: Option<f64>,
    /// System uptime in seconds.
    #[serde(default)]
    pub uptime_secs: Option<u64>,
    /// Ambient ship alert posture ("nominal" | "yellow").
    pub alert_level: String,
    /// Currently failed systemd units requiring operator attention.
    pub failed_units: Vec<String>,
    /// Human-readable alert banner text when `alert_level != "nominal"`.
    pub alert_summary: Option<String>,
    /// Number of currently enabled Standing Orders actively monitored by `sensor-array`.
    #[serde(default)]
    pub active_orders: u32,
    /// Number of enabled Standing Orders currently in triggered or error posture.
    #[serde(default)]
    pub triggered_orders: u32,
}

/// Evaluates timeline events (newest-first) and live unit states to determine
/// which systemd units are currently in an unresolved failed state.
#[must_use]
pub fn resolve_active_failed_units(
    timeline_events: &[Value],
    live_units: &[Value],
) -> (Vec<String>, Option<String>, Option<String>) {
    let mut active_failed = Vec::new();
    let mut resolved_units = HashSet::new();
    let mut primary_hypothesis = None;
    let mut primary_logs = None;

    // 1. Inspect live systemd units first
    for u in live_units {
        if u.get("active_state").and_then(Value::as_str) == Some("failed") {
            if let Some(name) = u.get("name").and_then(Value::as_str) {
                if !active_failed.contains(&name.to_string()) {
                    active_failed.push(name.to_string());
                }
            }
        }
    }

    // 2. Inspect recent timeline events (returned newest-first by `timeline_query`)
    for ev in timeline_events {
        let ev_type = ev.get("event_type").and_then(Value::as_str).unwrap_or("");
        let action = ev.get("action").and_then(Value::as_str).unwrap_or("");
        let details = ev.get("details");

        let unit_opt = details
            .and_then(|d| d.get("unit").or_else(|| d.get("target")))
            .and_then(Value::as_str)
            .or_else(|| action.strip_prefix("systemd_unit_failed:"))
            .or_else(|| action.strip_prefix("systemd_unit_recovered:"))
            .or_else(|| action.strip_prefix("restart_systemd_unit:"));

        let Some(unit_name) = unit_opt else {
            continue;
        };

        if ev_type == "service_recovery"
            || action.starts_with("systemd_unit_recovered:")
            || action == "restart_systemd_unit"
            || action.starts_with("restart_systemd_unit:")
        {
            resolved_units.insert(unit_name.to_string());
        } else if (ev_type == "service_failure" || action.starts_with("systemd_unit_failed:"))
            && !resolved_units.contains(unit_name)
        {
            if !active_failed.contains(&unit_name.to_string()) {
                active_failed.push(unit_name.to_string());
            }
            if primary_hypothesis.is_none() {
                primary_hypothesis = details
                    .and_then(|d| d.get("hypothesis"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
            }
            if primary_logs.is_none() {
                primary_logs = details
                    .and_then(|d| d.get("output"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
            }
        }
    }

    (active_failed, primary_hypothesis, primary_logs)
}

/// Gathers compact telemetry and Yellow Alert status for the HUD bar via MCP.
#[allow(clippy::too_many_lines)]
pub async fn query_hud_telemetry(mcp: &McpClient) -> Result<HudTelemetry> {
    let mut network_state = "unknown".to_string();
    let mut interface = None;
    let mut ip_address = None;
    let mut battery_percentage = None;
    let mut ac_online = None;
    let mut audio_volume = None;
    let mut audio_muted = None;
    let mut brightness_percentage = None;
    let mut bluetooth_connected: u32 = 0;
    let mut active_workspace = None;
    let mut cpu_load_1m = None;
    let mut mem_used_percent = None;
    let mut mem_used_mb = None;
    let mut mem_total_mb = None;
    let mut max_temp_c = None;
    let mut uptime_secs = None;
    let mut active_orders: u32 = 0;
    let mut triggered_orders: u32 = 0;

    // Reuse a single persistent Unix socket connection & MCP handshake across all telemetry calls
    let Ok(mut session) = mcp.connect().await else {
        return Ok(HudTelemetry {
            network_state,
            interface,
            ip_address,
            battery_percentage,
            ac_online,
            audio_volume,
            audio_muted,
            brightness_percentage,
            bluetooth_connected,
            active_workspace,
            cpu_load_1m,
            mem_used_percent,
            mem_used_mb,
            mem_total_mb,
            max_temp_c,
            uptime_secs,
            alert_level: "nominal".to_string(),
            failed_units: Vec::new(),
            alert_summary: None,
            active_orders,
            triggered_orders,
        });
    };

    // 1. Query network status
    if let Ok(net) = session
        .call_tool("network_get_status", serde_json::json!({}))
        .await
    {
        if let Some(state) = net.get("state").and_then(Value::as_str) {
            network_state = state.to_string();
        }
        if let Some(devices) = net.get("devices").and_then(Value::as_array) {
            for dev in devices {
                if dev.get("state").and_then(Value::as_str) == Some("activated") {
                    interface = dev
                        .get("interface")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    if let Some(ips) = dev.get("ip4_addresses").and_then(Value::as_array) {
                        if let Some(first_ip) = ips.first().and_then(Value::as_str) {
                            ip_address = Some(first_ip.to_string());
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2. Query power status
    if let Ok(power) = session
        .call_tool("power_get_status", serde_json::json!({}))
        .await
    {
        ac_online = power
            .get("on_battery")
            .and_then(Value::as_bool)
            .map(|on_bat| !on_bat);
        if let Some(devices) = power.get("devices").and_then(Value::as_array) {
            for dev in devices {
                if dev.get("device_type").and_then(Value::as_str) == Some("battery") {
                    battery_percentage = dev.get("percentage").and_then(Value::as_f64);
                    break;
                }
            }
        }
    }

    // 3. Query audio status
    if let Ok(audio) = session
        .call_tool("audio_get_status", serde_json::json!({}))
        .await
    {
        audio_volume = audio.get("sink_volume").and_then(Value::as_f64);
        audio_muted = audio.get("sink_muted").and_then(Value::as_bool);
    }

    // 3b. Query display backlight brightness
    if let Ok(disp) = session
        .call_tool("display_get_brightness", serde_json::json!({}))
        .await
    {
        brightness_percentage = disp.get("primary_percentage").and_then(Value::as_f64);
    }

    // 3c. Query connected Bluetooth devices
    if let Ok(bt) = session
        .call_tool("bluetooth_get_status", serde_json::json!({}))
        .await
    {
        if let Some(devs) = bt.get("devices").and_then(Value::as_array) {
            let count = devs
                .iter()
                .filter(|d| d.get("connected").and_then(Value::as_bool).unwrap_or(false))
                .count();
            bluetooth_connected = u32::try_from(count).unwrap_or(u32::MAX);
        }
    }

    // 4. Query active Hyprland workspace
    if let Ok(ws_list) = session
        .call_tool("hyprland_get_workspaces", serde_json::json!({}))
        .await
    {
        if let Some(arr) = ws_list.as_array() {
            let active = arr
                .iter()
                .find(|w| w.get("is_active").and_then(Value::as_bool).unwrap_or(false))
                .or_else(|| arr.first());

            if let Some(ws) = active {
                active_workspace = ws.get("id").and_then(Value::as_i64);
            }
        }
    }

    // 4b. Query pure-Rust system health (CPU load, RAM, thermals, uptime) for live QML schematics
    if let Ok(health) = session
        .call_tool("system_get_health", serde_json::json!({}))
        .await
    {
        uptime_secs = health.get("uptime_secs").and_then(Value::as_u64);
        cpu_load_1m = health
            .get("load_average")
            .and_then(|l| l.get("one_min"))
            .and_then(Value::as_f64);
        if let Some(mem) = health.get("memory") {
            mem_used_percent = mem.get("used_percent").and_then(Value::as_f64);
            mem_used_mb = mem.get("used_mb").and_then(Value::as_u64);
            mem_total_mb = mem.get("total_mb").and_then(Value::as_u64);
        }
        if let Some(thermals) = health.get("thermals").and_then(Value::as_array) {
            max_temp_c = thermals
                .iter()
                .filter_map(|t| t.get("temp_celsius").and_then(Value::as_f64))
                .reduce(f64::max);
        }
    }

    // 4c. Query active/triggered Standing Orders count for the HUD top-bar pill
    if let Ok(orders_res) = session
        .call_tool("orders_list", serde_json::json!({}))
        .await
    {
        if let Some(n) = orders_res.get("active_count").and_then(Value::as_u64) {
            active_orders = u32::try_from(n).unwrap_or(u32::MAX);
        }
        if let Some(n) = orders_res.get("triggered_count").and_then(Value::as_u64) {
            triggered_orders = u32::try_from(n).unwrap_or(u32::MAX);
        }
    }

    // 5. Query Yellow Alert posture from live systemd units (user + system scopes) + filtered Universal Memory events
    let mut live_units = session
        .call_tool("systemd_list_units", serde_json::json!({ "scope": "user" }))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    if let Some(sys_units) = session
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

    let timeline_events = session
        .call_tool(
            "timeline_query",
            serde_json::json!({
                "event_types": ["service_failure", "service_recovery"],
                "limit": 50
            }),
        )
        .await
        .ok()
        .and_then(|v| {
            v.as_array().cloned().or_else(|| {
                v.as_str()
                    .and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
            })
        })
        .unwrap_or_default();

    let (failed_units, hypothesis, log_excerpt) =
        resolve_active_failed_units(&timeline_events, &live_units);

    let (alert_level, alert_summary) = failed_units.first().map_or_else(
        || ("nominal".to_string(), None),
        |primary_unit| {
            let summary_banner = format!(
                "YELLOW ALERT // {} FAILED — CLICK TO TRIAGE",
                failed_units.join(", ")
            );
            let hyp = hypothesis.unwrap_or_else(|| {
                format!(
                    "Systemd unit '{primary_unit}' terminated abnormally and entered failed state."
                )
            });
            let logs = log_excerpt.unwrap_or_else(|| {
                format!("[systemd D-Bus] Unit {primary_unit}: ActiveState=failed, SubState=failed")
            });

            // Pre-stage a Yellow Alert remediation proposal in ProposalStore so the HUD or
            // conversational "Computer, engage" can immediately execute recovery.
            let prop = PendingProposal {
                id: format!("prop-yellow-alert-{primary_unit}"),
                category: "yellow_alert".to_string(),
                title: format!("Yellow Alert Diagnostic: {primary_unit}"),
                summary: hyp,
                diff: logs,
                status: "verified".to_string(),
                action: "restart_systemd_unit".to_string(),
                action_label: format!("Restart {primary_unit} & Clear Alert"),
                target: primary_unit.clone(),
                created_at: now_epoch_secs(),
            };
            let _ = ProposalStore::new().save(&prop);

            ("yellow".to_string(), Some(summary_banner))
        },
    );

    // Keep SessionStore aware of active failed unit if no unit was previously focused
    if let Some(primary_unit) = failed_units.first() {
        let session_store = SessionStore::new();
        let mut state = session_store.load();
        if state.last_unit.is_none() {
            state.last_unit = Some(primary_unit.clone());
            state.last_proposal_id = Some(format!("prop-yellow-alert-{primary_unit}"));
            state.last_action = Some("restart_systemd_unit".to_string());
            let _ = session_store.save(&mut state);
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
        brightness_percentage,
        bluetooth_connected,
        active_workspace,
        cpu_load_1m,
        mem_used_percent,
        mem_used_mb,
        mem_total_mb,
        max_temp_c,
        uptime_secs,
        alert_level,
        failed_units,
        alert_summary,
        active_orders,
        triggered_orders,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_resolve_active_failed_units_tracks_failures_and_recoveries() {
        // Timeline events are ordered newest-first
        let events = vec![
            json!({
                "event_type": "service_recovery",
                "action": "systemd_unit_recovered:redis.service",
                "details": { "unit": "redis.service" }
            }),
            json!({
                "event_type": "service_failure",
                "action": "systemd_unit_failed:redis.service",
                "details": {
                    "unit": "redis.service",
                    "hypothesis": "Redis OOM",
                    "output": "redisoom"
                }
            }),
            json!({
                "event_type": "service_failure",
                "action": "systemd_unit_failed:postgresql.service",
                "details": {
                    "unit": "postgresql.service",
                    "hypothesis": "Socket bind conflict in 'postgresql.service'",
                    "output": "FATAL: could not bind IPv4 address 127.0.0.1:5432"
                }
            }),
        ];

        let (failed, hyp, logs) = resolve_active_failed_units(&events, &[]);
        assert_eq!(failed, vec!["postgresql.service".to_string()]);
        assert_eq!(
            hyp.as_deref(),
            Some("Socket bind conflict in 'postgresql.service'")
        );
        assert!(logs.unwrap_or_default().contains("5432"));
    }
}
