//! MCP Tool definitions, schemas, and execution handlers.

use crate::dbus::{NetworkClient, PowerClient, SystemdClient, SystemdScope};
use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use crate::mcp::protocol::{CallToolResult, Tool};
use crate::media::MediaClient;
use crate::timeline::{
    format_iso_timestamp, now_epoch_secs, TimelineEntry, TimelineFilter, TimelineStore,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// Registry providing all MCP tools exposed by the `ISOLinear` Sensor Array.
#[derive(Debug, Clone)]
pub struct ToolRegistry {
    systemd: SystemdClient,
    network: NetworkClient,
    power: PowerClient,
    hyprland: HyprlandClient,
    media: MediaClient,
    timeline: Arc<TimelineStore>,
}

impl ToolRegistry {
    /// Initializes all subsystem clients and constructs the `ToolRegistry`.
    pub async fn new() -> Result<Self> {
        let systemd = SystemdClient::new().await?;
        let network = NetworkClient::new().await?;
        let power = PowerClient::new().await?;
        let hyprland = HyprlandClient::new();
        let session_conn = zbus::Connection::session().await.ok();
        let media = MediaClient::new(session_conn);
        let timeline = Arc::new(TimelineStore::open_default()?);

        Ok(Self {
            systemd,
            network,
            power,
            hyprland,
            media,
            timeline,
        })
    }

    /// Overrides the timeline store with a custom instance (e.g. in-memory for testing).
    #[must_use]
    pub fn with_timeline(mut self, timeline: Arc<TimelineStore>) -> Self {
        self.timeline = timeline;
        self
    }

    /// Returns the complete list of registered MCP tools and their schemas.
    #[must_use]
    pub fn list_tools(&self) -> Vec<Tool> {
        let mut tools = systemd_tools();
        tools.extend(telemetry_tools());
        tools.extend(audio_tools());
        tools.extend(hyprland_tools());
        tools.extend(holodeck_tools());
        tools.extend(timeline_tools());
        tools
    }

    /// Dispatches an MCP tool call to the designated subsystem handler.
    pub async fn call_tool(&self, name: &str, args: Value) -> Result<CallToolResult> {
        let start_time = std::time::Instant::now();
        let res = match name {
            "systemd_list_units" => self.handle_systemd_list(args.clone()).await,
            "systemd_get_unit_status" => self.handle_systemd_get(args.clone()).await,
            "systemd_get_unit_logs" => self.handle_systemd_logs(args.clone()).await,
            "systemd_restart_unit" => self.handle_systemd_restart(args.clone()).await,
            "network_get_status" => self.handle_network_status().await,
            "network_scan_wifi" => self.handle_network_scan_wifi().await,
            "power_get_status" => self.handle_power_status().await,
            "audio_get_status" => self.handle_audio_status().await,
            "audio_set_volume" => self.handle_audio_set_volume(args.clone()).await,
            "media_control" => self.handle_media_control(args.clone()).await,
            "hyprland_get_workspaces" => self.handle_hyprland_workspaces().await,
            "hyprland_get_windows" => self.handle_hyprland_windows().await,
            "hyprland_dispatch" => self.handle_hyprland_dispatch(args.clone()).await,
            "holodeck_exec" => self.handle_holodeck_exec(args.clone()).await,
            "holodeck_test_vm" => self.handle_holodeck_test_vm(args.clone()).await,
            "timeline_query" => self.handle_timeline_query(args.clone()).await,
            "timeline_record_event" => self.handle_timeline_record(args.clone()).await,
            unknown => Err(SensorError::InvalidRequest(format!(
                "Unknown tool: {unknown}"
            ))),
        };
        let duration_ms = u64::try_from(start_time.elapsed().as_millis()).unwrap_or(u64::MAX);

        // Auto-record tool execution into Universal Memory (skip timeline_query to avoid feedback loops)
        if name != "timeline_query" {
            let status = match &res {
                Ok(r) if r.is_error => "error",
                Ok(_) => "success",
                Err(_) => "error",
            };
            let details = match &res {
                Ok(r) => json!({
                    "arguments": &args,
                    "output": r.content.first().map(|c| &c.text),
                }),
                Err(e) => json!({
                    "arguments": &args,
                    "error": e.to_string(),
                }),
            };
            let now = now_epoch_secs();
            let _ = self.timeline.record_event(&TimelineEntry {
                id: None,
                timestamp: now,
                iso_timestamp: format_iso_timestamp(now),
                event_type: "tool_execution".to_string(),
                source: "sensor-array".to_string(),
                action: name.to_string(),
                status: status.to_string(),
                duration_ms: Some(duration_ms),
                details,
                tags: vec![tool_category(name).to_string()],
            });
        }

        res
    }

    async fn handle_systemd_list(&self, args: Value) -> Result<CallToolResult> {
        let scope = match args.get("scope").and_then(Value::as_str) {
            Some("user") => SystemdScope::User,
            Some("system") | None => SystemdScope::System,
            Some(other) => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid scope '{other}': expected 'system' or 'user'"
                )))
            }
        };
        let filter = args.get("filter").and_then(Value::as_str);

        let units = self.systemd.list_units(scope).await?;
        let filtered: Vec<_> = if let Some(pat) = filter {
            units.into_iter().filter(|u| u.name.contains(pat)).collect()
        } else {
            units
        };

        let json_str = serde_json::to_string_pretty(&filtered)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_systemd_get(&self, args: Value) -> Result<CallToolResult> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'name' argument".to_string()))?;

        let scope = match args.get("scope").and_then(Value::as_str) {
            Some("user") => SystemdScope::User,
            Some("system") | None => SystemdScope::System,
            Some(other) => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid scope '{other}': expected 'system' or 'user'"
                )))
            }
        };

        let details = self.systemd.get_unit_status(scope, name).await?;
        let json_str = serde_json::to_string_pretty(&details)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_systemd_restart(&self, args: Value) -> Result<CallToolResult> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'name' argument".to_string()))?;

        let scope = match args.get("scope").and_then(Value::as_str) {
            Some("system") => SystemdScope::System,
            Some("user") | None => SystemdScope::User,
            Some(other) => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid scope '{other}': expected 'system' or 'user'"
                )))
            }
        };

        let job_path = self.systemd.restart_unit(scope, name).await?;
        let response = json!({
            "unit": name,
            "scope": scope,
            "job_path": job_path,
            "status": "queued"
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &response,
        )?))
    }

    async fn handle_systemd_logs(&self, args: Value) -> Result<CallToolResult> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'name' argument".to_string()))?;

        let scope = match args.get("scope").and_then(Value::as_str) {
            Some("user") => SystemdScope::User,
            Some("system") | None => SystemdScope::System,
            Some(other) => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid scope '{other}': expected 'system' or 'user'"
                )))
            }
        };

        let lines = args
            .get("lines")
            .and_then(Value::as_u64)
            .map_or(50, |v| u32::try_from(v).unwrap_or(50));

        let logs = self.systemd.get_unit_logs(scope, name, lines).await?;
        let json_str = serde_json::to_string_pretty(&logs)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_network_status(&self) -> Result<CallToolResult> {
        let status = self.network.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_network_scan_wifi(&self) -> Result<CallToolResult> {
        let scan_result = self.network.scan_wifi().await?;
        let json_str = serde_json::to_string_pretty(&scan_result)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_power_status(&self) -> Result<CallToolResult> {
        let status = self.power.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_audio_status(&self) -> Result<CallToolResult> {
        let status = self.media.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_audio_set_volume(&self, args: Value) -> Result<CallToolResult> {
        if let Some(vol) = args.get("volume").and_then(Value::as_f64) {
            self.media.set_volume(vol).await?;
        }
        if let Some(mute) = args.get("mute").and_then(Value::as_bool) {
            self.media.set_mute(mute).await?;
        }
        let updated = self.media.get_status().await?;
        let json_str = serde_json::to_string_pretty(&updated)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_media_control(&self, args: Value) -> Result<CallToolResult> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'action' argument".to_string()))?;

        let player = args.get("player").and_then(Value::as_str);
        self.media.dispatch_mpris(player, action).await?;

        let response = json!({
            "action": action,
            "player": player.unwrap_or("default"),
            "status": "dispatched"
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &response,
        )?))
    }

    async fn handle_hyprland_workspaces(&self) -> Result<CallToolResult> {
        let workspaces = self.hyprland.get_workspaces().await?;
        let json_str = serde_json::to_string_pretty(&workspaces)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_hyprland_windows(&self) -> Result<CallToolResult> {
        let windows = self.hyprland.get_windows().await?;
        let json_str = serde_json::to_string_pretty(&windows)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_hyprland_dispatch(&self, args: Value) -> Result<CallToolResult> {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'command' argument".to_string()))?;

        let res = self.hyprland.dispatch(command).await?;
        let response = json!({
            "command": command,
            "result": res.trim()
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &response,
        )?))
    }

    async fn handle_holodeck_exec(&self, args: Value) -> Result<CallToolResult> {
        let cmd_values = args
            .get("command")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'command' array argument".to_string())
            })?;

        if cmd_values.is_empty() {
            return Err(SensorError::InvalidRequest(
                "'command' array cannot be empty".to_string(),
            ));
        }

        let mut command_args = Vec::with_capacity(cmd_values.len());
        for v in cmd_values {
            let arg_str = v.as_str().ok_or_else(|| {
                SensorError::InvalidRequest(format!("Command argument must be a string, got: {v}"))
            })?;
            command_args.push(arg_str);
        }

        let holodeck_bin = find_holodeck_bin();
        let mut cmd = tokio::process::Command::new(&holodeck_bin);
        cmd.arg("run");
        cmd.arg("--json");

        if let Some(ws) = args.get("workspace").and_then(Value::as_str) {
            validate_workspace_path_str(ws)?;
            cmd.arg("--workspace").arg(ws);
        }

        if let Some(net) = args.get("network").and_then(Value::as_bool) {
            if net {
                cmd.arg("--network");
            }
        }

        if let Some(env_obj) = args.get("env").and_then(Value::as_object) {
            for (k, v) in env_obj {
                if !is_valid_env_key(k) {
                    return Err(SensorError::InvalidRequest(format!(
                        "Invalid environment variable name '{k}': must match [A-Za-z_][A-Za-z0-9_]*"
                    )));
                }
                if let Some(val_str) = v.as_str() {
                    cmd.arg("--env").arg(format!("{k}={val_str}"));
                }
            }
        }

        cmd.arg("--");
        for arg in command_args {
            cmd.arg(arg);
        }

        let timeout_duration = std::time::Duration::from_secs(120);
        let output = match tokio::time::timeout(timeout_duration, cmd.output()).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                return Err(SensorError::ServiceUnavailable(format!(
                    "Failed to execute holodeck binary ({}): {e}",
                    holodeck_bin.display()
                )));
            }
            Err(_) => {
                return Ok(CallToolResult::error(
                    "Holodeck execution timed out after 120 seconds".to_string(),
                ));
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if !output.status.success() {
            let err_msg = if stdout.is_empty() { stderr } else { stdout };
            return Ok(CallToolResult::error(format!(
                "Holodeck execution failed (exit code {}): {err_msg}",
                output.status.code().unwrap_or(-1)
            )));
        }

        Ok(CallToolResult::success(stdout))
    }

    async fn handle_holodeck_test_vm(&self, args: Value) -> Result<CallToolResult> {
        let flake_ref = args
            .get("flake_ref")
            .and_then(Value::as_str)
            .unwrap_or(".#vm");

        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(60);

        let holodeck_bin = find_holodeck_bin();
        let mut cmd = tokio::process::Command::new(&holodeck_bin);
        cmd.arg("test-vm");
        cmd.arg("--flake").arg(flake_ref);
        cmd.arg("--timeout").arg(timeout_secs.to_string());
        cmd.arg("--json");

        let total_timeout = std::time::Duration::from_secs(timeout_secs.saturating_add(300));
        let output = match tokio::time::timeout(total_timeout, cmd.output()).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                return Err(SensorError::ServiceUnavailable(format!(
                    "Failed to execute holodeck binary ({}): {e}",
                    holodeck_bin.display()
                )));
            }
            Err(_) => {
                return Ok(CallToolResult::error(format!(
                    "Holodeck test-vm timed out after {} seconds",
                    total_timeout.as_secs()
                )));
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if !output.status.success() {
            let err_msg = if stdout.is_empty() { stderr } else { stdout };
            return Ok(CallToolResult::error(format!(
                "Holodeck test-vm failed (exit code {}): {err_msg}",
                output.status.code().unwrap_or(-1)
            )));
        }

        Ok(CallToolResult::success(stdout))
    }

    async fn handle_timeline_query(&self, args: Value) -> Result<CallToolResult> {
        let filter = TimelineFilter {
            since_seconds_ago: args.get("since_seconds_ago").and_then(Value::as_u64),
            only_errors: args
                .get("only_errors")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            event_type: args
                .get("event_type")
                .and_then(Value::as_str)
                .map(String::from),
            action: args.get("action").and_then(Value::as_str).map(String::from),
            status: args.get("status").and_then(Value::as_str).map(String::from),
            search: args.get("search").and_then(Value::as_str).map(String::from),
            limit: args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| u32::try_from(v).unwrap_or(20)),
        };

        let timeline = self.timeline.clone();
        let events = tokio::task::spawn_blocking(move || timeline.query_events(&filter))
            .await
            .map_err(|e| SensorError::Database(e.to_string()))??;

        let json_str = serde_json::to_string_pretty(&events)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_timeline_record(&self, args: Value) -> Result<CallToolResult> {
        let event_type = args
            .get("event_type")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'event_type' argument".to_string())
            })?;
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'action' argument".to_string()))?;
        let status = args.get("status").and_then(Value::as_str).unwrap_or("info");
        let details = args.get("details").cloned().unwrap_or_else(|| json!({}));
        let tags: Vec<String> = args
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();

        let now = now_epoch_secs();
        let entry = TimelineEntry {
            id: None,
            timestamp: now,
            iso_timestamp: format_iso_timestamp(now),
            event_type: event_type.to_string(),
            source: "client".to_string(),
            action: action.to_string(),
            status: status.to_string(),
            duration_ms: None,
            details,
            tags,
        };

        let timeline = self.timeline.clone();
        let id = tokio::task::spawn_blocking(move || timeline.record_event(&entry))
            .await
            .map_err(|e| SensorError::Database(e.to_string()))??;

        let res = json!({
            "recorded": true,
            "id": id,
            "timestamp": now,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }
}

fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => (),
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn validate_workspace_path_str(ws: &str) -> Result<()> {
    const ALLOWED_SUBDIRS: &[&str] = &["workspace", "src", "git", "projects", "dev", "code"];

    if ws.is_empty() {
        return Err(SensorError::InvalidRequest(
            "Workspace path cannot be empty".to_string(),
        ));
    }
    let p = std::path::Path::new(ws);
    if ws == "/"
        || ws.starts_with("/persist")
        || ws.starts_with("/etc")
        || ws.starts_with("/root")
        || ws.starts_with("/boot")
        || ws.starts_with("/sys")
        || ws.starts_with("/proc")
        || ws.starts_with("/dev")
        || ws.starts_with("/run")
    {
        return Err(SensorError::InvalidRequest(format!(
            "Workspace path '{ws}' violates sandbox security policy"
        )));
    }
    let is_tmp = is_temp_path_str(ws);
    for component in p.components() {
        if let std::path::Component::Normal(c) = component {
            let s = c.to_string_lossy();
            if s == ".ssh"
                || s == ".gnupg"
                || s == ".aws"
                || s == "secrets"
                || (!is_tmp && s.starts_with('.'))
                || (is_tmp && s.starts_with('.') && !s.starts_with(".tmp"))
            {
                return Err(SensorError::InvalidRequest(format!(
                    "Workspace path '{ws}' contains sensitive/hidden component '{s}'"
                )));
            }
        }
    }
    let mut is_allowed = is_tmp;
    if !is_allowed {
        if let Ok(rel) = p.strip_prefix("/home") {
            let mut comps = rel.components();
            let _user = comps.next();
            if let Some(sub) = comps.next() {
                let sub_str = sub.as_os_str().to_string_lossy();
                if ALLOWED_SUBDIRS.iter().any(|&d| d == sub_str) {
                    is_allowed = true;
                }
            }
        }
    }
    if !is_allowed {
        return Err(SensorError::InvalidRequest(format!(
            "Workspace path '{ws}' must reside under /tmp or ~/{{workspace, src, git, projects, dev, code}}"
        )));
    }
    Ok(())
}

fn is_temp_path_str(ws: &str) -> bool {
    if ws == "/tmp"
        || ws.starts_with("/tmp/")
        || ws == "/var/tmp"
        || ws.starts_with("/var/tmp/")
        || ws == "/build"
        || ws.starts_with("/build/")
    {
        return true;
    }
    let sys_tmp = std::env::temp_dir();
    if sys_tmp != std::path::Path::new("/") {
        let sys_tmp_str = sys_tmp.to_string_lossy();
        if ws == sys_tmp_str || ws.starts_with(&format!("{sys_tmp_str}/")) {
            return true;
        }
    }
    if let Some(tmpdir) = std::env::var_os("TMPDIR") {
        let p = std::path::Path::new(&tmpdir);
        if p != std::path::Path::new("/") {
            let p_str = p.to_string_lossy();
            if ws == p_str || ws.starts_with(&format!("{p_str}/")) {
                return true;
            }
        }
    }
    false
}

fn find_holodeck_bin() -> std::path::PathBuf {
    if let Ok(path) = std::env::var("HOLODECK_BIN") {
        return std::path::PathBuf::from(path);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("holodeck");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    let fallback = std::path::PathBuf::from("/run/current-system/sw/bin/holodeck");
    if fallback.exists() {
        return fallback;
    }
    std::path::PathBuf::from("holodeck")
}

fn systemd_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "systemd_list_units".to_string(),
            description: "List loaded and active systemd units within system or user scope."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["system", "user"],
                        "description": "System or user unit manager scope (default: 'system')"
                    },
                    "filter": {
                        "type": "string",
                        "description": "Optional substring filter applied against unit names"
                    }
                }
            }),
        },
        Tool {
            name: "systemd_get_unit_status".to_string(),
            description:
                "Get detailed load, active, sub-state, and enablement for a specific systemd unit."
                    .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Name of the systemd unit (e.g. 'NetworkManager.service', 'mako.service')"
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["system", "user"],
                        "description": "Scope to query (default: 'system')"
                    }
                }
            }),
        },
        Tool {
            name: "systemd_restart_unit".to_string(),
            description: "Restart a systemd service unit in user or system scope.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Name of the unit to restart"
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["system", "user"],
                        "description": "Scope where the unit resides (default: 'user')"
                    }
                }
            }),
        },
        Tool {
            name: "systemd_get_unit_logs".to_string(),
            description: "Retrieve recent journal logs for a systemd unit in system or user scope."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Name of the unit to inspect (e.g. 'NetworkManager.service')"
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["system", "user"],
                        "description": "Scope where the unit resides (default: 'system')"
                    },
                    "lines": {
                        "type": "integer",
                        "description": "Number of recent log lines to retrieve (default: 50, max: 500)"
                    }
                }
            }),
        },
    ]
}

fn telemetry_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "network_get_status".to_string(),
            description: "Query NetworkManager for overall connectivity, primary connection, network interfaces, and IP addresses."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "network_scan_wifi".to_string(),
            description: "Scan for nearby Wi-Fi access points, signal strengths, frequencies, and security."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "power_get_status".to_string(),
            description: "Query UPower for battery percentage, charging state, AC online status, and power devices."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
    ]
}

fn audio_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "audio_get_status".to_string(),
            description: "Query PipeWire audio sink volume, mute status, and active MPRIS media players."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "audio_set_volume".to_string(),
            description: "Set volume level (0.0 to 1.5) or mute state for the default PipeWire audio sink."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "volume": {
                        "type": "number",
                        "description": "Desired volume level as a float (e.g. 0.8 for 80%, up to 1.5)"
                    },
                    "mute": {
                        "type": "boolean",
                        "description": "Whether to mute (true) or unmute (false) the audio output"
                    }
                }
            }),
        },
        Tool {
            name: "media_control".to_string(),
            description: "Control MPRIS-compatible media playback (play_pause, play, pause, next, previous, stop)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["play_pause", "play", "pause", "next", "previous", "stop"],
                        "description": "Playback action to dispatch"
                    },
                    "player": {
                        "type": "string",
                        "description": "Optional specific media player bus name or alias (e.g. 'spotify')"
                    }
                }
            }),
        },
    ]
}

fn hyprland_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "hyprland_get_workspaces".to_string(),
            description: "Query Hyprland compositor for active workspaces, monitor assignments, and window counts."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "hyprland_get_windows".to_string(),
            description: "Query Hyprland compositor for all open application windows, titles, classes, and positions."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "hyprland_dispatch".to_string(),
            description: "Issue a dispatch command to Hyprland (e.g. switch workspace, launch application, close window)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["command"],
                "properties": {
                    "command": {
                        "type": "string",
                        "description": "Dispatch command (e.g. 'workspace 2', 'exec kitty', 'close', 'hl.dsp.focus({ workspace = 1 })')"
                    }
                }
            }),
        },
    ]
}

fn holodeck_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "holodeck_exec".to_string(),
            description: "Execute a command inside an ephemeral, hermetic Bubblewrap sandbox."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["command"],
                "properties": {
                    "command": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Command and arguments to execute inside the sandbox"
                    },
                    "workspace": {
                        "type": "string",
                        "description": "Optional host directory path to mount as /workspace"
                    },
                    "network": {
                        "type": "boolean",
                        "description": "Whether to allow outbound network connectivity (default: false)"
                    },
                    "env": {
                        "type": "object",
                        "description": "Optional environment variables to inject into the sandbox"
                    }
                }
            }),
        },
        Tool {
            name: "holodeck_test_vm".to_string(),
            description:
                "Simulate and validate a NixOS system configuration inside an ephemeral MicroVM."
                    .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "flake_ref": {
                        "type": "string",
                        "description": "Nix flake attribute to test (default: '.#vm')"
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "description": "Maximum seconds to wait for boot completion (default: 60)"
                    }
                }
            }),
        },
    ]
}

fn timeline_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "timeline_query".to_string(),
            description: "Queries the ISOLinear Universal Memory event store for past tool executions, system events, errors, and sandbox sessions.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "since_seconds_ago": {
                        "type": "integer",
                        "description": "Optional time window in seconds (e.g., 1200 for events within the last 20 minutes)"
                    },
                    "only_errors": {
                        "type": "boolean",
                        "description": "If true, only returns failed events or error occurrences"
                    },
                    "event_type": {
                        "type": "string",
                        "description": "Filter by event category (e.g. 'tool_execution', 'user_prompt', 'service_event')"
                    },
                    "action": {
                        "type": "string",
                        "description": "Filter by specific action or tool name (e.g. 'holodeck_exec', 'systemd_restart_unit')"
                    },
                    "search": {
                        "type": "string",
                        "description": "Substring search within event details, arguments, or error logs"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of events to return (default: 20, max: 100)"
                    }
                }
            }),
        },
        Tool {
            name: "timeline_record_event".to_string(),
            description: "Appends a custom audit event, user prompt, or milestone into the ISOLinear Universal Memory timeline.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["event_type", "action"],
                "properties": {
                    "event_type": {
                        "type": "string",
                        "description": "Event category (e.g. 'user_prompt', 'audit_milestone', 'diagnostic')"
                    },
                    "action": {
                        "type": "string",
                        "description": "Name of the action or milestone"
                    },
                    "status": {
                        "type": "string",
                        "enum": ["success", "error", "info", "warning"],
                        "description": "Status classification of the event (default: 'info')"
                    },
                    "details": {
                        "description": "Structured details or message describing the event"
                    },
                    "tags": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional list of tags for categorical searching"
                    }
                }
            }),
        },
    ]
}

fn tool_category(name: &str) -> &'static str {
    if name.starts_with("systemd") {
        "systemd"
    } else if name.starts_with("network") {
        "network"
    } else if name.starts_with("power") {
        "power"
    } else if name.starts_with("audio") || name.starts_with("media") {
        "media"
    } else if name.starts_with("hyprland") {
        "hyprland"
    } else if name.starts_with("holodeck") {
        "holodeck"
    } else if name.starts_with("timeline") {
        "timeline"
    } else {
        "general"
    }
}
