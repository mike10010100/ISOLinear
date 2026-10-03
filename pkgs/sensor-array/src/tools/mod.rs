//! MCP Tool definitions, schemas, and execution handlers.

use crate::dbus::{NetworkClient, PowerClient, SystemdClient, SystemdScope};
use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use crate::mcp::protocol::{CallToolResult, Tool};
use serde_json::{json, Value};

/// Registry providing all MCP tools exposed by the `ISOLinear` Sensor Array.
#[derive(Debug, Clone)]
pub struct ToolRegistry {
    systemd: SystemdClient,
    network: NetworkClient,
    power: PowerClient,
    hyprland: HyprlandClient,
}

impl ToolRegistry {
    /// Initializes all subsystem clients and constructs the `ToolRegistry`.
    pub async fn new() -> Result<Self> {
        let systemd = SystemdClient::new().await?;
        let network = NetworkClient::new().await?;
        let power = PowerClient::new().await?;
        let hyprland = HyprlandClient::new();

        Ok(Self {
            systemd,
            network,
            power,
            hyprland,
        })
    }

    /// Returns the complete list of registered MCP tools and their schemas.
    #[must_use]
    pub fn list_tools(&self) -> Vec<Tool> {
        let mut tools = systemd_tools();
        tools.extend(telemetry_tools());
        tools.extend(hyprland_tools());
        tools.extend(holodeck_tools());
        tools
    }

    /// Dispatches an MCP tool call to the designated subsystem handler.
    pub async fn call_tool(&self, name: &str, args: Value) -> Result<CallToolResult> {
        match name {
            "systemd_list_units" => self.handle_systemd_list(args).await,
            "systemd_get_unit_status" => self.handle_systemd_get(args).await,
            "systemd_restart_unit" => self.handle_systemd_restart(args).await,
            "network_get_status" => self.handle_network_status().await,
            "power_get_status" => self.handle_power_status().await,
            "hyprland_get_workspaces" => self.handle_hyprland_workspaces().await,
            "hyprland_get_windows" => self.handle_hyprland_windows().await,
            "hyprland_dispatch" => self.handle_hyprland_dispatch(args).await,
            "holodeck_exec" => self.handle_holodeck_exec(args).await,
            "holodeck_test_vm" => self.handle_holodeck_test_vm(args).await,
            unknown => Err(SensorError::InvalidRequest(format!(
                "Unknown tool: {unknown}"
            ))),
        }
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
            Some("user") => SystemdScope::User,
            Some("system") | None => SystemdScope::System,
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

    async fn handle_network_status(&self) -> Result<CallToolResult> {
        let status = self.network.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_power_status(&self) -> Result<CallToolResult> {
        let status = self.power.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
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
            cmd.arg("--workspace").arg(ws);
        }

        if let Some(net) = args.get("network").and_then(Value::as_bool) {
            if net {
                cmd.arg("--network");
            }
        }

        if let Some(env_obj) = args.get("env").and_then(Value::as_object) {
            for (k, v) in env_obj {
                if let Some(val_str) = v.as_str() {
                    cmd.arg("--env").arg(format!("{k}={val_str}"));
                }
            }
        }

        cmd.arg("--");
        for arg in command_args {
            cmd.arg(arg);
        }

        let output = cmd.output().await.map_err(|e| {
            SensorError::ServiceUnavailable(format!(
                "Failed to execute holodeck binary ({}): {e}",
                holodeck_bin.display()
            ))
        })?;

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

        let output = cmd.output().await.map_err(|e| {
            SensorError::ServiceUnavailable(format!(
                "Failed to execute holodeck binary ({}): {e}",
                holodeck_bin.display()
            ))
        })?;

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
