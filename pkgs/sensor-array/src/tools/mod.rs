//! MCP Tool definitions, schemas, and execution handlers.

use crate::canvas::{CanvasManager, ScreenAnnotation, ThemePatch};
use crate::dbus::{BluetoothClient, NetworkClient, PowerClient, SystemdClient, SystemdScope};
use crate::desktop::DesktopClient;
use crate::display::DisplayClient;
use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use crate::input::{self, InputAction};
use crate::mcp::protocol::{CallToolResult, Tool};
use crate::media::MediaClient;
use crate::orders::{
    evaluate_standing_order, OrderAction, OrderCheck, OrderCondition, OrderStore, StandingOrder,
};
use crate::system::SystemClient;
use crate::timeline::{
    format_iso_timestamp, now_epoch_secs, TimelineEntry, TimelineFilter, TimelineStore,
};
use crate::vision::{self, CaptureRegion, ScreenCaptureRequest};
use serde_json::{json, Value};
use std::sync::Arc;

/// Registry providing all MCP tools exposed by the `ISOLinear` Sensor Array.
#[derive(Debug, Clone)]
pub struct ToolRegistry {
    systemd: SystemdClient,
    network: NetworkClient,
    bluetooth: BluetoothClient,
    power: PowerClient,
    display: DisplayClient,
    system: SystemClient,
    desktop: DesktopClient,
    canvas: CanvasManager,
    hyprland: HyprlandClient,
    media: MediaClient,
    holodeck_sessions: Arc<holodeck::WorktreeSessionManager>,
    timeline: Arc<TimelineStore>,
}

impl ToolRegistry {
    /// Initializes all subsystem clients and constructs the `ToolRegistry`.
    pub async fn new() -> Result<Self> {
        let systemd = SystemdClient::new().await?;
        let network = NetworkClient::new().await?;
        let bluetooth = BluetoothClient::new().await?;
        let power = PowerClient::new().await?;
        let system_conn = zbus::Connection::system().await.ok();
        let session_conn = zbus::Connection::session().await.ok();
        let display = DisplayClient::new(system_conn.clone());
        let system = SystemClient::new(system_conn);
        let desktop = DesktopClient::new(session_conn.clone());
        let canvas = CanvasManager::new();
        let hyprland = HyprlandClient::new();
        let media = MediaClient::new(session_conn);
        let holodeck_sessions = Arc::new(holodeck::WorktreeSessionManager::new());
        let timeline = Arc::new(TimelineStore::open_default()?);

        Ok(Self {
            systemd,
            network,
            bluetooth,
            power,
            display,
            system,
            desktop,
            canvas,
            hyprland,
            media,
            holodeck_sessions,
            timeline,
        })
    }

    /// Overrides the timeline store with a custom instance (e.g. in-memory for testing).
    #[must_use]
    pub fn with_timeline(mut self, timeline: Arc<TimelineStore>) -> Self {
        self.timeline = timeline;
        self
    }

    /// Overrides the canvas manager with a custom instance (e.g. temp paths for testing).
    #[must_use]
    pub fn with_canvas(mut self, canvas: CanvasManager) -> Self {
        self.canvas = canvas;
        self
    }

    /// Returns a reference to the underlying `SystemdClient`.
    #[must_use]
    pub const fn systemd(&self) -> &SystemdClient {
        &self.systemd
    }

    /// Returns a reference to the underlying `TimelineStore`.
    #[must_use]
    pub const fn timeline(&self) -> &Arc<TimelineStore> {
        &self.timeline
    }

    /// Returns the complete list of registered MCP tools and their schemas,
    /// dynamically appending any locally installed, verifier-marked `mcp_tool` chips.
    #[must_use]
    pub fn list_tools(&self) -> Vec<Tool> {
        let mut tools = systemd_tools();
        tools.extend(telemetry_tools());
        tools.extend(display_and_system_tools());
        tools.extend(audio_tools());
        tools.extend(desktop_tools());
        tools.extend(canvas_and_theme_tools());
        tools.extend(hyprland_tools());
        tools.extend(holodeck_tools());
        tools.extend(workspace_and_os_tools());
        tools.extend(chip_tools());
        tools.extend(vision_and_input_tools());
        tools.extend(standing_order_tools());
        tools.extend(llm_config_tools());
        tools.extend(timeline_tools());

        let builtin_names: std::collections::HashSet<String> =
            tools.iter().map(|t| t.name.clone()).collect();
        for rec in isolinear_core::ChipManager::new().list_verified_mcp_tools() {
            if let Some(desc) = rec.mcp_tool {
                if !builtin_names.contains(&desc.tool_name) {
                    tools.push(Tool {
                        name: desc.tool_name,
                        description: format!(
                            "[Isolinear Chip: {} v{}] {}",
                            rec.manifest.id, rec.manifest.version, desc.description
                        ),
                        input_schema: desc.input_schema,
                    });
                }
            }
        }
        tools
    }

    /// Dispatches an MCP tool call to the designated subsystem handler.
    pub async fn call_tool(&self, name: &str, args: Value) -> Result<CallToolResult> {
        let start_time = std::time::Instant::now();
        let mut is_dynamic_mcp_tool = false;
        let res = match name {
            "systemd_list_units" => self.handle_systemd_list(args.clone()).await,
            "systemd_get_unit_status" => self.handle_systemd_get(args.clone()).await,
            "systemd_get_unit_logs" => self.handle_systemd_logs(args.clone()).await,
            "systemd_restart_unit" => self.handle_systemd_restart(args.clone()).await,
            "network_get_status" => self.handle_network_status().await,
            "network_scan_wifi" => self.handle_network_scan_wifi().await,
            "bluetooth_get_status" => self.handle_bluetooth_status().await,
            "bluetooth_control" => self.handle_bluetooth_control(args.clone()).await,
            "power_get_status" => self.handle_power_status().await,
            "display_get_brightness" => self.handle_display_get_brightness().await,
            "display_set_brightness" => self.handle_display_set_brightness(args.clone()).await,
            "system_get_health" => self.handle_system_get_health(),
            "system_session_control" => self.handle_system_session_control(args.clone()).await,
            "audio_get_status" => self.handle_audio_status().await,
            "audio_set_volume" => self.handle_audio_set_volume(args.clone()).await,
            "media_control" => self.handle_media_control(args.clone()).await,
            "notify_send" => self.handle_notify_send(args.clone()).await,
            "clipboard_get" => self.handle_clipboard_get().await,
            "clipboard_set" => self.handle_clipboard_set(args.clone()).await,
            "canvas_render_qml" => self.handle_canvas_render_qml(args.clone()).await,
            "canvas_list_panels" => self.handle_canvas_list_panels(),
            "canvas_pin" => self.handle_canvas_pin(args.clone()).await,
            "canvas_focus" => self.handle_canvas_focus(args.clone()).await,
            "canvas_open_file" => self.handle_canvas_open_file(args.clone()).await,
            "canvas_dismiss" => self.handle_canvas_dismiss(args.clone()).await,
            "canvas_undo" => self.handle_canvas_undo().await,
            "canvas_annotate" => self.handle_canvas_annotate(args.clone()).await,
            "canvas_clear_annotations" => self.handle_canvas_clear_annotations().await,
            "screen_capture" => Self::handle_screen_capture(args.clone()).await,
            "input_act" => Self::handle_input_act(args.clone()).await,
            "input_abort" => self.handle_input_abort(args.clone()).await,
            "input_resume" => Self::handle_input_resume(),
            "theme_get" => self.handle_theme_get(),
            "theme_set" => self.handle_theme_set(args.clone()).await,
            "hyprland_get_workspaces" => self.handle_hyprland_workspaces().await,
            "hyprland_get_windows" => self.handle_hyprland_windows().await,
            "hyprland_dispatch" => self.handle_hyprland_dispatch(args.clone()).await,
            "holodeck_exec" => self.handle_holodeck_exec(args.clone()).await,
            "holodeck_synthesize" => self.handle_holodeck_synthesize(args.clone()).await,
            "holodeck_test_vm" => self.handle_holodeck_test_vm(args.clone()).await,
            "holodeck_session_create" => self.handle_holodeck_session_create(args.clone()).await,
            "holodeck_session_exec" => self.handle_holodeck_session_exec(args.clone()).await,
            "holodeck_session_diff" => self.handle_holodeck_session_diff(args.clone()).await,
            "holodeck_session_destroy" => self.handle_holodeck_session_destroy(args.clone()).await,
            "intent_open_file" => self.handle_intent_open_file(args.clone()).await,
            "fs_list" => self.handle_fs_list(&args),
            "fs_read" => self.handle_fs_read(&args),
            "nix_search" => self.handle_nix_search(args.clone()).await,
            "os_validate_adaptive_module" => {
                self.handle_os_validate_adaptive_module(args.clone()).await
            }
            "chip_search" => self.handle_chip_search(&args).await,
            "chip_create" => self.handle_chip_create(&args),
            "chip_install" => self.handle_chip_install(args.clone()).await,
            "chip_verify" => self.handle_chip_verify(args.clone()).await,
            "chip_remove" => self.handle_chip_remove(&args),
            "chip_export" => self.handle_chip_export(&args),
            "orders_create" => Self::handle_orders_create(&args),
            "orders_list" => Self::handle_orders_list(),
            "orders_run_now" => self.handle_orders_run_now(args.clone()).await,
            "orders_toggle" => Self::handle_orders_toggle(&args),
            "orders_delete" => Self::handle_orders_delete(&args),
            "llm_get_config" => Self::handle_llm_get_config(),
            "llm_set_config" => Self::handle_llm_set_config(&args),
            "llm_list_models" => Self::handle_llm_list_models(args.clone()).await,
            "timeline_query" => self.handle_timeline_query(args.clone()).await,
            "timeline_record_event" => self.handle_timeline_record(args.clone()).await,
            unknown => {
                is_dynamic_mcp_tool = true;
                Self::handle_dynamic_mcp_tool(unknown, &args).await
            }
        };
        let duration_ms = u64::try_from(start_time.elapsed().as_millis()).unwrap_or(u64::MAX);
        if is_audit_worthy_tool(name) || is_dynamic_mcp_tool {
            self.record_tool_audit_event(name, &args, &res, duration_ms, is_dynamic_mcp_tool);
        }

        res
    }

    fn record_tool_audit_event(
        &self,
        name: &str,
        args: &Value,
        res: &Result<CallToolResult>,
        duration_ms: u64,
        is_dynamic_mcp_tool: bool,
    ) {
        let status = match res {
            Ok(r) if r.is_error => "error",
            Ok(_) => "success",
            Err(_) => "error",
        };
        let details = match res {
            Ok(r) => json!({
                "arguments": args,
                "output": r.content.first().map(|c| truncate_utf8(&c.text, 8192)),
            }),
            Err(e) => json!({
                "arguments": args,
                "error": truncate_utf8(&e.to_string(), 8192),
            }),
        };
        let now = now_epoch_secs();
        let category = if is_dynamic_mcp_tool {
            "mcp_tool_chip"
        } else {
            tool_category(name)
        };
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
            tags: vec![category.to_string()],
        });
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

        if !is_unit_allowed_for_restart(name) {
            return Err(SensorError::InvalidRequest(format!(
                "Unit '{name}' is blocked by restart safety policy (must be a valid non-critical .service, .socket, or .timer unit)"
            )));
        }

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

    async fn handle_bluetooth_status(&self) -> Result<CallToolResult> {
        let status = self.bluetooth.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_bluetooth_control(&self, args: Value) -> Result<CallToolResult> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'action' argument".to_string()))?;
        let device = args.get("device").and_then(Value::as_str);
        let result = self.bluetooth.control(action, device).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &result,
        )?))
    }

    async fn handle_display_get_brightness(&self) -> Result<CallToolResult> {
        let status = self.display.get_brightness().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_display_set_brightness(&self, args: Value) -> Result<CallToolResult> {
        let percentage = args.get("percentage").and_then(Value::as_f64);
        let delta = args.get("delta").and_then(Value::as_f64);
        let device = args.get("device").and_then(Value::as_str);
        let updated = self
            .display
            .set_brightness(percentage, delta, device)
            .await?;
        let json_str = serde_json::to_string_pretty(&updated)?;
        Ok(CallToolResult::success(json_str))
    }

    fn handle_system_get_health(&self) -> Result<CallToolResult> {
        let health = self.system.get_health();
        let json_str = serde_json::to_string_pretty(&health)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_system_session_control(&self, args: Value) -> Result<CallToolResult> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'action' argument".to_string()))?;
        let confirm = args
            .get("confirm")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let result = self.system.session_control(action, confirm).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &result,
        )?))
    }

    async fn handle_notify_send(&self, args: Value) -> Result<CallToolResult> {
        let summary = args
            .get("summary")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'summary' argument".to_string()))?;
        let body = args.get("body").and_then(Value::as_str).unwrap_or("");
        let urgency = args
            .get("urgency")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        let timeout_ms = args
            .get("timeout_ms")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(5000);

        let id = self
            .desktop
            .notify(summary, body, urgency, timeout_ms)
            .await?;
        let resp = json!({
            "notification_id": id,
            "summary": summary,
            "urgency": urgency,
            "status": "sent"
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &resp,
        )?))
    }

    async fn handle_clipboard_get(&self) -> Result<CallToolResult> {
        let text = self.desktop.clipboard_get().await?;
        let resp = json!({
            "text": text,
            "bytes": text.len()
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &resp,
        )?))
    }

    async fn handle_clipboard_set(&self, args: Value) -> Result<CallToolResult> {
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'text' argument".to_string()))?;
        let bytes = self.desktop.clipboard_set(text).await?;
        let resp = json!({
            "bytes": bytes,
            "status": "copied"
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &resp,
        )?))
    }

    async fn handle_canvas_render_qml(&self, args: Value) -> Result<CallToolResult> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let title = args.get("title").and_then(Value::as_str).unwrap_or(id);
        let kind = args.get("kind").and_then(Value::as_str).unwrap_or("panel");

        let theme = self.canvas.get_theme();
        let qml_source = if let Some(src) = args.get("qml_source").and_then(Value::as_str) {
            src.to_string()
        } else if let Some(template) = args.get("template").and_then(Value::as_str) {
            if kind.eq_ignore_ascii_case("screensaver")
                || matches!(
                    template.trim().to_ascii_lowercase().as_str(),
                    "starfield" | "orbital_clock" | "telemetry_matrix" | "minimal"
                )
            {
                crate::canvas::templates::render_screensaver_qml(
                    template,
                    &theme.accent,
                    &theme.bg_dark,
                )
            } else {
                crate::canvas::templates::render_schematic_qml(template, title, &theme.accent)
            }
        } else {
            return Err(SensorError::InvalidRequest(
                "Either 'qml_source' or 'template' must be provided".to_string(),
            ));
        };

        let data = args.get("data");
        let pin = args.get("pin").and_then(Value::as_bool);
        let meta = self
            .canvas
            .render_qml_with_options(id, title, kind, &qml_source, data, pin)
            .await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &meta,
        )?))
    }

    fn handle_canvas_list_panels(&self) -> Result<CallToolResult> {
        let summary = self.canvas.list_panels();
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &summary,
        )?))
    }

    async fn handle_canvas_pin(&self, args: Value) -> Result<CallToolResult> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(true);
        let summary = self.canvas.pin_panel(id, pinned).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &summary,
        )?))
    }

    async fn handle_canvas_focus(&self, args: Value) -> Result<CallToolResult> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let meta = self.canvas.focus_panel(id).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &meta,
        )?))
    }

    async fn handle_canvas_open_file(&self, args: Value) -> Result<CallToolResult> {
        let target = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'path' argument".to_string()))?;
        let pin = args.get("pin").and_then(Value::as_bool);
        let custom_title = args.get("title").and_then(Value::as_str);

        let plan = isolinear_core::opener::resolve_open_plan(target, false, false)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let mut data = isolinear_core::opener::inspect_structured_file(target)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        let panel_id = data
            .get("panel_id")
            .and_then(Value::as_str)
            .unwrap_or("file-inspector")
            .to_string();
        let file_name = data
            .get("file_name")
            .and_then(Value::as_str)
            .unwrap_or("Data Inspector")
            .to_string();
        let title = custom_title.map_or_else(|| format!("DATA // {file_name}"), String::from);

        if let Some(obj) = data.as_object_mut() {
            obj.insert("panel_id".to_string(), json!(panel_id));
        }

        let theme = self.canvas.get_theme();
        let qml_source =
            crate::canvas::templates::render_schematic_qml("data_inspector", &title, &theme.accent);
        let meta = self
            .canvas
            .render_qml_with_options(&panel_id, &title, "panel", &qml_source, Some(&data), pin)
            .await?;

        let res = json!({
            "panel": meta,
            "plan": plan,
            "summary": data.get("summary").cloned().unwrap_or(Value::Null),
            "format": data.get("format").cloned().unwrap_or(Value::Null),
            "stats": data.get("stats").cloned().unwrap_or(Value::Null),
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_canvas_dismiss(&self, args: Value) -> Result<CallToolResult> {
        let remove_id = args.get("remove_id").and_then(Value::as_str);
        let res = self.canvas.dismiss(remove_id).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_canvas_undo(&self) -> Result<CallToolResult> {
        let snap = self.canvas.undo_last().await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &snap,
        )?))
    }

    fn handle_theme_get(&self) -> Result<CallToolResult> {
        let theme = self.canvas.get_theme();
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &theme,
        )?))
    }

    async fn handle_theme_set(&self, args: Value) -> Result<CallToolResult> {
        let patch = ThemePatch {
            preset: args.get("preset").and_then(Value::as_str).map(String::from),
            accent: args.get("accent").and_then(Value::as_str).map(String::from),
            bg: args.get("bg").and_then(Value::as_str).map(String::from),
            wallpaper_style: args
                .get("wallpaper_style")
                .and_then(Value::as_str)
                .map(String::from),
            screensaver_style: args
                .get("screensaver_style")
                .and_then(Value::as_str)
                .map(String::from),
            rounding: args
                .get("rounding")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
            gaps_in: args
                .get("gaps_in")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
            gaps_out: args
                .get("gaps_out")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
            blur_enabled: args.get("blur_enabled").and_then(Value::as_bool),
            preview_screensaver: args
                .get("preview_screensaver")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        let updated = self.canvas.set_theme(&patch).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &updated,
        )?))
    }

    async fn handle_audio_status(&self) -> Result<CallToolResult> {
        let status = self.media.get_status().await?;
        let json_str = serde_json::to_string_pretty(&status)?;
        Ok(CallToolResult::success(json_str))
    }

    async fn handle_audio_set_volume(&self, args: Value) -> Result<CallToolResult> {
        let player = args.get("player").and_then(Value::as_str);
        if let Some(vol) = args.get("volume").and_then(Value::as_f64) {
            if let Some(p) = player {
                self.media.set_player_volume(Some(p), vol).await?;
            } else {
                self.media.set_volume(vol).await?;
            }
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

    #[allow(clippy::too_many_lines)]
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
            command_args.push(arg_str.to_string());
        }

        let workspace = if let Some(ws) = args.get("workspace").and_then(Value::as_str) {
            Some(validate_workspace_path_str(ws)?)
        } else {
            None
        };

        let worktree = if let Some(repo_str) = args.get("worktree_repo").and_then(Value::as_str) {
            if workspace.is_some() {
                return Err(SensorError::InvalidRequest(
                    "Cannot specify both 'workspace' and 'worktree_repo'".to_string(),
                ));
            }
            let repo_path = validate_workspace_path_str(repo_str)?;
            let commit_ish = args
                .get("worktree_ref")
                .and_then(Value::as_str)
                .map(String::from);
            let capture_diff = args
                .get("capture_diff")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            Some(holodeck::worktree::GitWorktreeConfig {
                repo_path,
                commit_ish,
                capture_diff,
            })
        } else {
            None
        };

        let (profile_network, profile_timeout, profile_rw_binds) =
            if let Some(profile_name) = args.get("profile").and_then(Value::as_str) {
                let prof = holodeck::sandbox::load_profile(profile_name)
                    .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
                let mut binds = Vec::with_capacity(prof.allowed_directories.len());
                for dir in &prof.allowed_directories {
                    let valid_dir = validate_workspace_path_str(dir)?;
                    binds.push((valid_dir.clone(), valid_dir));
                }
                (prof.network, prof.timeout_secs, binds)
            } else {
                (false, 120, Vec::new())
            };

        let network = args
            .get("network")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || profile_network;

        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(profile_timeout);

        let mut env = std::collections::HashMap::new();
        if let Some(env_obj) = args.get("env").and_then(Value::as_object) {
            for (k, v) in env_obj {
                holodeck::sandbox::validate_env_key(k)
                    .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
                if let Some(val_str) = v.as_str() {
                    env.insert(k.clone(), val_str.to_string());
                }
            }
        }

        let limits = parse_resource_limits(&args);

        let sandbox_cfg = holodeck::SandboxConfig {
            workspace,
            worktree,
            network,
            allow_wayland: false,
            env,
            ro_binds: Vec::new(),
            rw_binds: profile_rw_binds,
            command: command_args,
            timeout_secs,
            limits,
        };

        match holodeck::run_sandbox(sandbox_cfg).await {
            Ok(output) => {
                if output.exit_code != 0 {
                    let err_msg = if output.stdout.is_empty() {
                        output.stderr
                    } else {
                        output.stdout
                    };
                    return Ok(CallToolResult::error(format!(
                        "Holodeck execution failed (exit code {}): {err_msg}",
                        output.exit_code
                    )));
                }
                if output.worktree_diff.is_some() {
                    let json_str = serde_json::to_string_pretty(&output)?;
                    Ok(CallToolResult::success(json_str))
                } else {
                    Ok(CallToolResult::success(output.stdout))
                }
            }
            Err(e) => Ok(CallToolResult::error(format!(
                "Holodeck execution failed: {e}"
            ))),
        }
    }

    async fn handle_holodeck_synthesize(&self, args: Value) -> Result<CallToolResult> {
        let pkg_values = args
            .get("packages")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'packages' array argument".to_string())
            })?;

        if pkg_values.is_empty() {
            return Err(SensorError::InvalidRequest(
                "'packages' array cannot be empty".to_string(),
            ));
        }

        let mut packages = Vec::with_capacity(pkg_values.len());
        for v in pkg_values {
            let pkg_str = v.as_str().ok_or_else(|| {
                SensorError::InvalidRequest(format!("Package name must be a string, got: {v}"))
            })?;
            let valid_pkg = holodeck::validate_package_name(pkg_str)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
            if !packages.contains(&valid_pkg) {
                packages.push(valid_pkg);
            }
        }

        let mut command = Vec::new();
        if let Some(cmd_values) = args.get("command").and_then(Value::as_array) {
            for v in cmd_values {
                let arg_str = v.as_str().ok_or_else(|| {
                    SensorError::InvalidRequest(format!(
                        "Command argument must be a string, got: {v}"
                    ))
                })?;
                command.push(arg_str.to_string());
            }
        }

        let workspace = if let Some(ws) = args.get("workspace").and_then(Value::as_str) {
            Some(validate_workspace_path_str(ws)?)
        } else {
            None
        };

        let persist_shell_nix = args
            .get("persist_shell_nix")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let network = args
            .get("network")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(120);

        let flake_ref = args
            .get("flake_ref")
            .and_then(Value::as_str)
            .map(String::from);

        let synth_cfg = holodeck::SynthConfig {
            packages,
            command,
            workspace,
            persist_shell_nix,
            network,
            timeout_secs,
            flake_ref,
            limits: parse_resource_limits(&args),
        };

        match holodeck::run_synthesized_sandbox(synth_cfg).await {
            Ok(result) => {
                let json_str = serde_json::to_string_pretty(&result)?;
                if result.sandbox_output.exit_code == 0 {
                    Ok(CallToolResult::success(json_str))
                } else {
                    Ok(CallToolResult::error(json_str))
                }
            }
            Err(e) => Ok(CallToolResult::error(format!(
                "Holodeck environment synthesis failed: {e}"
            ))),
        }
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

        let vm_cfg = holodeck::VmTestConfig {
            flake_ref: flake_ref.to_string(),
            timeout_secs,
        };

        match holodeck::simulate_vm(vm_cfg).await {
            Ok(test_result) => {
                let json_str = serde_json::to_string_pretty(&test_result)?;
                if test_result.passed {
                    Ok(CallToolResult::success(json_str))
                } else {
                    Ok(CallToolResult::error(json_str))
                }
            }
            Err(e) => Ok(CallToolResult::error(format!(
                "Holodeck test-vm failed: {e}"
            ))),
        }
    }

    async fn handle_holodeck_session_create(&self, args: Value) -> Result<CallToolResult> {
        let repo_str = args
            .get("repo_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'repo_path' argument".to_string())
            })?;
        let repo_path = validate_workspace_path_str(repo_str)?;
        let commit_ish = args
            .get("commit_ish")
            .and_then(Value::as_str)
            .map(String::from);

        let info = self
            .holodeck_sessions
            .create_session(repo_path, commit_ish)
            .await
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &info,
        )?))
    }

    async fn handle_holodeck_session_exec(&self, args: Value) -> Result<CallToolResult> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'session_id' argument".to_string())
            })?;
        let cmd_values = args
            .get("command")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'command' array argument".to_string())
            })?;
        let mut command = Vec::with_capacity(cmd_values.len());
        for v in cmd_values {
            let s = v.as_str().ok_or_else(|| {
                SensorError::InvalidRequest(format!("Command argument must be a string, got: {v}"))
            })?;
            command.push(s.to_string());
        }
        if command.is_empty() {
            return Err(SensorError::InvalidRequest(
                "Command array cannot be empty".to_string(),
            ));
        }

        let network = args
            .get("network")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(120);
        let mut env = std::collections::HashMap::new();
        if let Some(env_obj) = args.get("env").and_then(Value::as_object) {
            for (k, v) in env_obj {
                holodeck::sandbox::validate_env_key(k)
                    .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
                if let Some(val_str) = v.as_str() {
                    env.insert(k.clone(), val_str.to_string());
                }
            }
        }

        let out = self
            .holodeck_sessions
            .exec_in_session(
                session_id,
                command,
                network,
                env,
                timeout_secs,
                parse_resource_limits(&args),
            )
            .await
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        let json_str = serde_json::to_string_pretty(&out)?;
        if out.exit_code == 0 {
            Ok(CallToolResult::success(json_str))
        } else {
            Ok(CallToolResult::error(json_str))
        }
    }

    async fn handle_holodeck_session_diff(&self, args: Value) -> Result<CallToolResult> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'session_id' argument".to_string())
            })?;
        let diff = self
            .holodeck_sessions
            .diff_session(session_id)
            .await
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let res = json!({
            "session_id": session_id,
            "has_changes": diff.is_some(),
            "diff": diff.unwrap_or_default(),
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_holodeck_session_destroy(&self, args: Value) -> Result<CallToolResult> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'session_id' argument".to_string())
            })?;
        let res = self
            .holodeck_sessions
            .destroy_session(session_id)
            .await
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_intent_open_file(&self, args: Value) -> Result<CallToolResult> {
        let target = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'path' argument".to_string()))?;
        let force_sandbox = args
            .get("sandbox")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let trust = args.get("trust").and_then(Value::as_bool).unwrap_or(false);
        let execute = args
            .get("execute")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let render_canvas = args
            .get("render_canvas")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let pin = args.get("pin").and_then(Value::as_bool);

        if render_canvas {
            return self
                .handle_canvas_open_file(json!({
                    "path": target,
                    "pin": pin,
                }))
                .await;
        }

        let plan = isolinear_core::opener::resolve_open_plan(target, force_sandbox, trust)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        let mut sandbox_preview: Option<String> = None;
        let mut executed = false;

        if execute {
            if plan.strategy.starts_with("holodeck_sandboxed") {
                let host_file = std::path::PathBuf::from(&plan.resolved_path);
                let safe_name: String = host_file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("payload")
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let sandbox_cfg = holodeck::SandboxConfig {
                    workspace: None,
                    worktree: None,
                    network: false,
                    allow_wayland: false,
                    env: std::collections::HashMap::new(),
                    ro_binds: vec![(
                        host_file,
                        std::path::PathBuf::from(format!("/workspace/{safe_name}")),
                    )],
                    rw_binds: Vec::new(),
                    command: plan.sandbox_inspect_command.clone(),
                    timeout_secs: 30,
                    limits: holodeck::ResourceLimits {
                        max_output_bytes: 65_536,
                        max_memory_mb: Some(512),
                        max_cpu_secs: Some(15),
                        max_pids: Some(64),
                    },
                };
                if let Ok(out) = holodeck::run_sandbox(sandbox_cfg).await {
                    executed = true;
                    let text = if out.stdout.trim().is_empty() {
                        out.stderr.trim().to_string()
                    } else {
                        out.stdout.trim().to_string()
                    };
                    if !text.is_empty() {
                        sandbox_preview = Some(text);
                    }
                }
            } else if let Some((bin, cmd_args)) = plan.launch_command.split_first() {
                if tokio::process::Command::new(bin)
                    .args(cmd_args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .is_ok()
                {
                    executed = true;
                }
            }
        }

        let res = json!({
            "plan": plan,
            "executed": executed,
            "sandbox_preview": sandbox_preview,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    fn handle_fs_list(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'path' argument".to_string()))?;
        let max_entries = args
            .get("max_entries")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(100);
        let res = crate::fs_nix::list_workspace_dir(path, max_entries)?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    fn handle_fs_read(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'path' argument".to_string()))?;
        let start_line = args
            .get("start_line")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(1);
        let max_lines = args
            .get("max_lines")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(200);
        let res = crate::fs_nix::read_workspace_file(path, start_line, max_lines)?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_nix_search(&self, args: Value) -> Result<CallToolResult> {
        let _ = self;
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'query' argument".to_string()))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(15);
        let res = crate::fs_nix::search_nixpkgs(query, limit).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_os_validate_adaptive_module(&self, args: Value) -> Result<CallToolResult> {
        let _ = self;
        let flake_dir = args
            .get("flake_dir")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'flake_dir' argument".to_string())
            })?;
        let module_name = args
            .get("module_name")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'module_name' argument".to_string())
            })?;
        let nix_source = args
            .get("nix_source")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'nix_source' argument".to_string())
            })?;
        let run_dry_build = args
            .get("run_dry_build")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let run_vm_test = args
            .get("run_vm_test")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let res = crate::fs_nix::validate_adaptive_module(
            flake_dir,
            module_name,
            nix_source,
            run_dry_build,
            run_vm_test,
        )
        .await?;
        let ready = res
            .get("ready_to_apply")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let text = serde_json::to_string_pretty(&res)?;
        if ready {
            Ok(CallToolResult::success(text))
        } else {
            Ok(CallToolResult::error(text))
        }
    }

    fn build_chip_manager(args: &Value) -> Result<isolinear_core::ChipManager> {
        let base = isolinear_core::ChipManager::new();
        let mut registries: Vec<std::path::PathBuf> = base.registry_dirs().to_vec();
        if let Some(reg_str) = args.get("registry_dir").and_then(Value::as_str) {
            let safe_reg = isolinear_core::validate_workspace_path_str(reg_str)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
            if !registries.contains(&safe_reg) {
                registries.insert(0, safe_reg);
            }
        }
        Ok(isolinear_core::ChipManager::with_paths(
            base.install_dir().to_path_buf(),
            registries,
        ))
    }

    async fn handle_chip_search(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let mgr = Self::build_chip_manager(args)?;
        let query = args.get("query").and_then(Value::as_str);
        let kind = match args.get("kind").and_then(Value::as_str) {
            Some(raw) if !raw.trim().is_empty() => Some(
                isolinear_core::ChipKind::parse(raw)
                    .map_err(|e| SensorError::InvalidRequest(e.to_string()))?,
            ),
            _ => None,
        };
        let include_remote = args
            .get("include_remote")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let explicit_index_url = args
            .get("index_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let chips = mgr.search_chips(query, kind);
        let cache_path = isolinear_core::default_chip_index_cache_path();

        let (remote_index, remote_synced, remote_source, remote_error) =
            if include_remote || explicit_index_url.is_some() {
                let target_url = explicit_index_url.map_or_else(
                    || {
                        std::env::var("ISOLINEAR_CHIP_INDEX_URL")
                            .ok()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                isolinear_core::DEFAULT_COMMUNITY_CHIP_INDEX_URL.to_string()
                            })
                    },
                    String::from,
                );
                match fetch_chip_registry_index(&target_url).await {
                    Ok(idx) => {
                        let _ = isolinear_core::save_cached_chip_index(&cache_path, &idx);
                        (Some(idx), true, Some(target_url), None)
                    }
                    Err(err) => {
                        let cached = isolinear_core::load_cached_chip_index(&cache_path);
                        (cached, false, Some(target_url), Some(err))
                    }
                }
            } else {
                let cached = isolinear_core::load_cached_chip_index(&cache_path);
                (cached, false, None, None)
            };

        let gallery =
            isolinear_core::merge_chip_gallery(&chips, remote_index.as_ref(), query, kind);

        let res = json!({
            "count": chips.len(),
            "gallery_count": gallery.len(),
            "install_dir": mgr.install_dir().to_string_lossy(),
            "chips": chips,
            "gallery": gallery,
            "remote_synced": remote_synced,
            "remote_source": remote_source,
            "remote_error": remote_error,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    fn handle_chip_create(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let content = args
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'content' argument".to_string()))?;
        let install_after = args
            .get("install")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let manifest = parse_chip_manifest_from_args(args)?;
        let validated_id = isolinear_core::validate_chip_id(&manifest.id)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let mgr = isolinear_core::ChipManager::new();

        let dest_path = match args.get("dest_dir").and_then(Value::as_str) {
            Some(raw) if !raw.trim().is_empty() => isolinear_core::validate_workspace_path_str(raw)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?,
            _ if install_after => mgr.install_dir().join(&validated_id),
            _ => {
                return Err(SensorError::InvalidRequest(
                    "Missing 'dest_dir' argument (or set 'install': true to write directly into the local chip library)".to_string(),
                ));
            }
        };

        let mut rec = if manifest.kind == isolinear_core::ChipKind::McpTool {
            let desc = parse_mcp_tool_descriptor_from_args(args, &manifest)?;
            mgr.create_mcp_tool_chip(&dest_path, &manifest, content, &desc)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?
        } else {
            mgr.create_chip(&dest_path, &manifest, content)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?
        };

        if install_after && !rec.installed {
            rec = mgr
                .install_chip(&rec.chip_dir)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        }
        Ok(CallToolResult::success(serde_json::to_string_pretty(&rec)?))
    }

    async fn handle_chip_verify(&self, args: Value) -> Result<CallToolResult> {
        let chip_id_raw = args
            .get("chip_id")
            .or_else(|| args.get("id"))
            .or_else(|| args.get("target"))
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'chip_id' argument".to_string()))?;
        let slug = isolinear_core::validate_chip_id(chip_id_raw)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let mgr = isolinear_core::ChipManager::new();
        let installed_dir = mgr.install_dir().join(&slug);
        let rec = mgr.inspect_chip(&installed_dir).map_err(|e| {
            SensorError::InvalidRequest(format!(
                "Chip '{slug}' is not installed in '{}' ({e}); install it with chip_install first",
                mgr.install_dir().display()
            ))
        })?;
        if rec.manifest.kind != isolinear_core::ChipKind::McpTool {
            return Err(SensorError::InvalidRequest(format!(
                "Chip '{slug}' is kind '{}'; only 'mcp_tool' chips require Holodeck verifier marks",
                rec.manifest.kind.as_str()
            )));
        }
        if !rec.integrity_verified {
            return Err(SensorError::InvalidRequest(format!(
                "Refusing to verify chip '{slug}': SHA-256 entrypoint integrity mismatch (declared: {}, computed: {})",
                rec.manifest.integrity.as_deref().unwrap_or("none"),
                rec.computed_integrity
            )));
        }
        let desc = rec.mcp_tool.as_ref().ok_or_else(|| {
            SensorError::InvalidRequest(format!(
                "Chip '{slug}' is missing a validated '{}'",
                isolinear_core::MCP_TOOL_DESCRIPTOR_FILE
            ))
        })?;

        let out = execute_mcp_tool_in_holodeck(&rec, desc, &desc.verifier_args, false).await?;
        let failure_reasons = evaluate_verifier_output(desc, &out);

        let now = now_epoch_secs();
        if !failure_reasons.is_empty() {
            let _ = std::fs::remove_file(installed_dir.join(isolinear_core::VERIFIER_MARK_FILE));
            let reason = failure_reasons.join("; ");
            self.record_verifier_mark_event(
                &slug,
                "error",
                out.duration_ms,
                json!({
                    "chip_id": slug,
                    "tool_name": desc.tool_name,
                    "verified": false,
                    "reason": reason,
                    "exit_code": out.exit_code,
                    "stdout": truncate_utf8(&out.stdout, 4096),
                    "stderr": truncate_utf8(&out.stderr, 4096),
                }),
            );
            let payload = json!({
                "verified": false,
                "chip_id": slug,
                "tool_name": desc.tool_name,
                "reason": reason,
                "exit_code": out.exit_code,
                "stdout": out.stdout,
                "stderr": out.stderr,
                "duration_ms": out.duration_ms,
            });
            return Ok(CallToolResult::error(serde_json::to_string_pretty(
                &payload,
            )?));
        }

        let (verified_rec, mark) = mgr
            .stamp_verifier_mark(&slug, now)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        self.record_verifier_mark_event(
            &slug,
            "success",
            out.duration_ms,
            json!({
                "chip_id": slug,
                "tool_name": desc.tool_name,
                "verified": true,
                "mark_digest": mark.mark_digest,
                "entrypoint_integrity": mark.entrypoint_integrity,
                "descriptor_integrity": mark.descriptor_integrity,
            }),
        );

        let payload = json!({
            "verified": true,
            "chip_id": verified_rec.manifest.id,
            "tool_name": desc.tool_name,
            "mark": mark,
            "stdout": out.stdout,
            "stderr": out.stderr,
            "duration_ms": out.duration_ms,
            "registered_live": true,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &payload,
        )?))
    }

    fn record_verifier_mark_event(
        &self,
        slug: &str,
        status: &str,
        duration_ms: u64,
        details: Value,
    ) {
        let now = now_epoch_secs();
        let _ = self.timeline.record_event(&TimelineEntry {
            id: None,
            timestamp: now,
            iso_timestamp: format_iso_timestamp(now),
            event_type: "verifier_mark".to_string(),
            source: "sensor-array".to_string(),
            action: format!("chip_verify:{slug}"),
            status: status.to_string(),
            duration_ms: Some(duration_ms),
            details,
            tags: vec!["chips".to_string(), "verifier".to_string()],
        });
    }

    fn handle_chip_remove(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let chip_id_raw = args
            .get("chip_id")
            .or_else(|| args.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'chip_id' argument".to_string()))?;
        let mgr = isolinear_core::ChipManager::new();
        let removed = mgr
            .remove_installed_chip(chip_id_raw)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let res = json!({
            "removed": removed,
            "chip_id": chip_id_raw,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_dynamic_mcp_tool(tool_name: &str, args: &Value) -> Result<CallToolResult> {
        let mgr = isolinear_core::ChipManager::new();
        if let Some(rec) = mgr.find_verified_mcp_tool(tool_name) {
            let desc = rec.mcp_tool.as_ref().ok_or_else(|| {
                SensorError::InvalidRequest(format!(
                    "Dynamic MCP tool '{tool_name}' has missing descriptor"
                ))
            })?;
            let out = execute_mcp_tool_in_holodeck(&rec, desc, args, true).await?;
            if out.exit_code == 0 {
                let trimmed = out.stdout.trim();
                let formatted = serde_json::from_str::<Value>(trimmed).map_or_else(
                    |_| out.stdout.clone(),
                    |val| serde_json::to_string_pretty(&val).unwrap_or_else(|_| out.stdout.clone()),
                );
                return Ok(CallToolResult::success(formatted));
            }
            let err_payload = json!({
                "tool_name": tool_name,
                "chip_id": rec.manifest.id,
                "exit_code": out.exit_code,
                "stdout": out.stdout,
                "stderr": out.stderr,
                "duration_ms": out.duration_ms,
            });
            return Ok(CallToolResult::error(serde_json::to_string_pretty(
                &err_payload,
            )?));
        }

        // Check whether an installed but unverified/tampered mcp_tool chip owns this tool name
        if let Ok(normalized) = isolinear_core::validate_mcp_tool_name(tool_name) {
            for rec in mgr.list_installed() {
                if rec.manifest.kind == isolinear_core::ChipKind::McpTool
                    && rec
                        .mcp_tool
                        .as_ref()
                        .is_some_and(|d| d.tool_name == normalized)
                {
                    return Err(SensorError::InvalidRequest(format!(
                        "Dynamic MCP tool '{tool_name}' (chip '{}') is installed but NOT runtime-verified (missing or invalidated verifier mark); run chip_verify before invoking it",
                        rec.manifest.id
                    )));
                }
            }
        }

        Err(SensorError::InvalidRequest(format!(
            "Unknown tool: {tool_name}"
        )))
    }

    async fn handle_chip_install(&self, args: Value) -> Result<CallToolResult> {
        let target = args
            .get("target")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'target' argument".to_string()))?;
        let activate = args
            .get("activate")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        // If the caller supplied a remote Git/GitHub chip ref, let ChipManager validate & fetch it;
        // if it supplied a local filesystem path rather than a registry slug, validate workspace policy.
        let is_remote_ref = target.starts_with("github:")
            || target.starts_with("https://")
            || target.starts_with("git+file://");
        let resolved_target = if is_remote_ref {
            target.to_string()
        } else if target.contains('/') || target.starts_with('.') {
            isolinear_core::validate_workspace_path_str(target)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?
                .to_string_lossy()
                .to_string()
        } else {
            target.to_string()
        };

        let mgr = Self::build_chip_manager(&args)?;
        let installed = mgr
            .install_chip(&resolved_target)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        let activation = if activate {
            self.activate_installed_chip(&installed).await?
        } else {
            json!({ "activated": false })
        };

        let res = json!({
            "chip": installed,
            "activation": activation,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn activate_installed_chip(
        &self,
        installed: &isolinear_core::ChipRecord,
    ) -> Result<Value> {
        let entry_text = std::fs::read_to_string(&installed.entrypoint_path)
            .map_err(|e| SensorError::ServiceUnavailable(e.to_string()))?;
        match installed.manifest.kind {
            isolinear_core::ChipKind::QmlPanel => {
                let meta = self
                    .canvas
                    .render_qml(
                        &installed.manifest.id,
                        &installed.manifest.name,
                        "panel",
                        &entry_text,
                    )
                    .await?;
                Ok(json!({ "activated": true, "mode": "canvas_panel", "panel": meta }))
            }
            isolinear_core::ChipKind::Screensaver => {
                let meta = self
                    .canvas
                    .render_qml(
                        &installed.manifest.id,
                        &installed.manifest.name,
                        "screensaver",
                        &entry_text,
                    )
                    .await?;
                Ok(json!({ "activated": true, "mode": "screensaver", "panel": meta }))
            }
            isolinear_core::ChipKind::Theme => {
                let patch_val: Value = serde_json::from_str(&entry_text)
                    .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
                let patch = theme_patch_from_json(&patch_val);
                let theme = self.canvas.set_theme(&patch).await?;
                Ok(json!({ "activated": true, "mode": "theme", "theme": theme }))
            }
            isolinear_core::ChipKind::AdaptiveModule => Ok(json!({
                "activated": false,
                "mode": "adaptive_module_ready",
                "recommended_module_name": format!("{}.nix", installed.manifest.id),
                "nix_source": entry_text,
                "next_step": "Validate via os_validate_adaptive_module and stage a reversible proposal before switching NixOS generations."
            })),
            isolinear_core::ChipKind::McpTool => Ok(json!({
                "activated": false,
                "mode": "mcp_tool_pending_verification",
                "tool_name": installed.mcp_tool.as_ref().map(|d| d.tool_name.as_str()),
                "runtime_verified": installed.runtime_verified,
                "next_step": "Run `chip_verify` with chip_id to execute the deterministic Holodeck verifier, stamp VerifierMark, and register this dynamic tool live in sensor-array."
            })),
            isolinear_core::ChipKind::Bundle => {
                Ok(json!({ "activated": false, "mode": "bundle_installed" }))
            }
        }
    }

    fn handle_chip_export(&self, args: &Value) -> Result<CallToolResult> {
        let _ = self;
        let source_raw = args
            .get("source_file")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'source_file' argument".to_string())
            })?;
        let dest_raw = args
            .get("dest_dir")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing 'dest_dir' argument".to_string())
            })?;
        let safe_dest = isolinear_core::validate_workspace_path_str(dest_raw)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

        let manifest = parse_chip_manifest_from_args(args)?;
        let mgr = isolinear_core::ChipManager::new();
        let exported = mgr
            .export_asset_as_chip(std::path::Path::new(source_raw), &safe_dest, &manifest)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &exported,
        )?))
    }

    async fn handle_timeline_query(&self, args: Value) -> Result<CallToolResult> {
        let event_types = args
            .get("event_types")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());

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
            event_types,
            action: args.get("action").and_then(Value::as_str).map(String::from),
            status: args.get("status").and_then(Value::as_str).map(String::from),
            search: args.get("search").and_then(Value::as_str).map(String::from),
            semantic: args.get("semantic").and_then(Value::as_bool),
            limit: args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| u32::try_from(v).unwrap_or(20)),
        };

        let timeline = self.timeline.clone();
        let events = tokio::task::spawn_blocking(move || timeline.query_events(&filter))
            .await
            .map_err(|e| SensorError::ServiceUnavailable(e.to_string()))??;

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
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            });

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
            .map_err(|e| SensorError::ServiceUnavailable(e.to_string()))??;

        let res = json!({
            "recorded": true,
            "id": id,
            "timestamp": now,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_screen_capture(args: Value) -> Result<CallToolResult> {
        let active_window_only = args
            .get("active_window_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let include_base64 = args
            .get("include_base64")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        let region = if let Some(reg) = args.get("region") {
            let x = reg
                .get("x")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| {
                    SensorError::InvalidRequest("region.x must be an integer".to_string())
                })?;
            let y = reg
                .get("y")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| {
                    SensorError::InvalidRequest("region.y must be an integer".to_string())
                })?;
            let width = reg
                .get("width")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| {
                    SensorError::InvalidRequest(
                        "region.width must be a positive integer".to_string(),
                    )
                })?;
            let height = reg
                .get("height")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| {
                    SensorError::InvalidRequest(
                        "region.height must be a positive integer".to_string(),
                    )
                })?;
            Some(CaptureRegion {
                x,
                y,
                width,
                height,
            })
        } else {
            None
        };

        let result = vision::capture_screen(&ScreenCaptureRequest {
            region,
            active_window_only,
            include_base64,
        })
        .await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &result,
        )?))
    }

    async fn handle_canvas_annotate(&self, args: Value) -> Result<CallToolResult> {
        let raw_list = args.get("annotations").cloned().ok_or_else(|| {
            SensorError::InvalidRequest("Missing required parameter: annotations".to_string())
        })?;
        let annotations: Vec<ScreenAnnotation> = serde_json::from_value(raw_list)?;
        let summary = args
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let ttl_secs = args.get("ttl_secs").and_then(Value::as_u64).unwrap_or(15);

        let state = self
            .canvas
            .set_annotations(annotations, summary, ttl_secs)
            .await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &state,
        )?))
    }

    async fn handle_canvas_clear_annotations(&self) -> Result<CallToolResult> {
        let cleared = self.canvas.clear_annotations().await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &json!({ "cleared": cleared }),
        )?))
    }

    async fn handle_input_act(args: Value) -> Result<CallToolResult> {
        let action: InputAction = serde_json::from_value(args)?;
        let outcome = input::execute_input_action(&action).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &outcome,
        )?))
    }

    async fn handle_input_abort(&self, args: Value) -> Result<CallToolResult> {
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("Operator emergency kill-switch triggered");
        let path = input::trigger_gui_abort(reason)?;
        let _ = self.canvas.clear_annotations().await;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &json!({
                "aborted": true,
                "reason": reason,
                "lock_path": path.to_string_lossy(),
            }),
        )?))
    }

    fn handle_input_resume() -> Result<CallToolResult> {
        let was_aborted = input::clear_gui_abort()?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &json!({
                "resumed": true,
                "was_aborted": was_aborted,
            }),
        )?))
    }

    fn handle_orders_create(args: &Value) -> Result<CallToolResult> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'name' argument".to_string()))?;
        let description = args
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let interval_secs = args
            .get("interval_secs")
            .and_then(Value::as_u64)
            .unwrap_or(60);
        let cooldown_secs = args
            .get("cooldown_secs")
            .and_then(Value::as_u64)
            .unwrap_or(300);

        let check_val = args
            .get("check")
            .cloned()
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'check' argument".to_string()))?;
        let check: OrderCheck = serde_json::from_value(check_val).map_err(|e| {
            SensorError::InvalidRequest(format!("Invalid standing order 'check': {e}"))
        })?;
        let cond_val = args.get("condition").cloned().ok_or_else(|| {
            SensorError::InvalidRequest("Missing 'condition' argument".to_string())
        })?;
        let condition: OrderCondition = serde_json::from_value(cond_val).map_err(|e| {
            SensorError::InvalidRequest(format!("Invalid standing order 'condition': {e}"))
        })?;
        let action_val = args
            .get("action")
            .cloned()
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'action' argument".to_string()))?;
        let action: OrderAction = serde_json::from_value(action_val).map_err(|e| {
            SensorError::InvalidRequest(format!("Invalid standing order 'action': {e}"))
        })?;

        let order = StandingOrder {
            id: id.to_string(),
            name: name.to_string(),
            description,
            enabled,
            interval_secs,
            cooldown_secs,
            check,
            condition,
            action,
            created_at: now_epoch_secs(),
            last_checked_at: None,
            last_triggered_at: None,
            last_status: "pending".to_string(),
            last_observation: None,
            last_verifier_digest: None,
            trigger_count: 0,
        };
        let saved = OrderStore::new().upsert(&order)?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &saved,
        )?))
    }

    fn handle_orders_list() -> Result<CallToolResult> {
        let store = OrderStore::new();
        let orders = store.load();
        let (active_count, triggered_count) = store.summary_counts();
        let payload = json!({
            "count": orders.len(),
            "active_count": active_count,
            "triggered_count": triggered_count,
            "orders": orders,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &payload,
        )?))
    }

    async fn handle_orders_run_now(&self, args: Value) -> Result<CallToolResult> {
        let order_id = args
            .get("id")
            .or_else(|| args.get("order_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let bypass_cooldown = args
            .get("bypass_cooldown")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let store = OrderStore::new();
        let outcome = evaluate_standing_order(self, &store, order_id, bypass_cooldown).await?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &outcome,
        )?))
    }

    fn handle_orders_toggle(args: &Value) -> Result<CallToolResult> {
        let order_id = args
            .get("id")
            .or_else(|| args.get("order_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let enabled = args
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| {
                SensorError::InvalidRequest("Missing boolean 'enabled' argument".to_string())
            })?;
        let updated = OrderStore::new().toggle(order_id, enabled)?;
        Ok(CallToolResult::success(serde_json::to_string_pretty(
            &updated,
        )?))
    }

    fn handle_orders_delete(args: &Value) -> Result<CallToolResult> {
        let order_id = args
            .get("id")
            .or_else(|| args.get("order_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
        let deleted = OrderStore::new().delete(order_id)?;
        let res = json!({
            "deleted": deleted,
            "id": order_id,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    fn handle_llm_get_config() -> Result<CallToolResult> {
        let cfg_path = isolinear_core::default_llm_config_path();
        let (provider, endpoint, model, timeout_secs, num_ctx, source) =
            resolve_effective_llm_settings(&cfg_path);
        let has_key = resolve_llm_api_key_present(&cfg_path, &provider);
        let res = json!({
            "provider": provider,
            "endpoint": endpoint,
            "model": model,
            "timeout_secs": timeout_secs,
            "num_ctx": num_ctx,
            "api_key_configured": has_key,
            "source": source,
            "config_path": cfg_path.to_string_lossy(),
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    fn handle_llm_set_config(args: &Value) -> Result<CallToolResult> {
        let cfg_path = isolinear_core::default_llm_config_path();
        if args.get("reset").and_then(Value::as_bool).unwrap_or(false) {
            let removed = isolinear_core::reset_llm_config_at(&cfg_path)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
            let (provider, endpoint, model, timeout_secs, num_ctx, source) =
                resolve_effective_llm_settings(&cfg_path);
            let res = json!({
                "reset": removed,
                "provider": provider,
                "endpoint": endpoint,
                "model": model,
                "timeout_secs": timeout_secs,
                "num_ctx": num_ctx,
                "source": source,
            });
            return Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?));
        }

        let (cur_provider, cur_endpoint, cur_model, cur_timeout, cur_num_ctx, _) =
            resolve_effective_llm_settings(&cfg_path);
        let provider = match args.get("provider").and_then(Value::as_str) {
            Some(p) => isolinear_core::normalize_llm_provider(p)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?,
            None => cur_provider.clone(),
        };
        let endpoint = args.get("endpoint").and_then(Value::as_str).map_or_else(
            || {
                if provider == cur_provider {
                    cur_endpoint.clone()
                } else {
                    isolinear_core::default_endpoint_for_provider(&provider).to_string()
                }
            },
            String::from,
        );
        let model = args.get("model").and_then(Value::as_str).map_or_else(
            || {
                if provider == cur_provider {
                    cur_model.clone()
                } else {
                    isolinear_core::default_model_for_provider(&provider).to_string()
                }
            },
            String::from,
        );
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(cur_timeout);
        let num_ctx = args.get("num_ctx").and_then(Value::as_u64).or(cur_num_ctx);

        let persisted = isolinear_core::PersistedLlmConfig {
            provider,
            endpoint,
            model,
            timeout_secs,
            num_ctx,
            updated_at: now_epoch_secs(),
        };
        let saved = isolinear_core::save_llm_config_to(&cfg_path, &persisted)
            .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
        let res = json!({
            "saved": true,
            "config_path": cfg_path.to_string_lossy(),
            "config": saved,
            "api_key_configured": resolve_llm_api_key_present(&cfg_path, &saved.provider),
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }

    async fn handle_llm_list_models(args: Value) -> Result<CallToolResult> {
        let cfg_path = isolinear_core::default_llm_config_path();
        let (cur_provider, cur_endpoint, _, _, _, _) = resolve_effective_llm_settings(&cfg_path);
        let provider = match args.get("provider").and_then(Value::as_str) {
            Some(p) => isolinear_core::normalize_llm_provider(p)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?,
            None => cur_provider.clone(),
        };
        let endpoint = match args.get("endpoint").and_then(Value::as_str) {
            Some(u) => isolinear_core::validate_llm_endpoint(u)
                .map_err(|e| SensorError::InvalidRequest(e.to_string()))?,
            None => {
                if provider == cur_provider {
                    cur_endpoint
                } else {
                    isolinear_core::default_endpoint_for_provider(&provider).to_string()
                }
            }
        };
        let api_key = resolve_llm_api_key_value(&cfg_path, &provider);
        let (online, models, error) =
            probe_llm_models(&provider, &endpoint, api_key.as_deref()).await;
        let res = json!({
            "online": online,
            "provider": provider,
            "endpoint": endpoint,
            "count": models.len(),
            "models": models,
            "error": error,
        });
        Ok(CallToolResult::success(serde_json::to_string_pretty(&res)?))
    }
}

/// Returns `true` if executing this MCP tool represents a discrete mutating or execution event
/// that should be automatically recorded into Layer 5 Universal Memory (`timeline.db`).
///
/// High-frequency read-only telemetry polls (`network_get_status`, `power_get_status`,
/// `audio_get_status`, `hyprland_get_*`, `systemd_list_units`, etc.) and explicit timeline
/// operations (`timeline_query`, `timeline_record_event`) are excluded to prevent polling floods
/// and duplicate records.
#[must_use]
pub fn is_audit_worthy_tool(name: &str) -> bool {
    matches!(
        name,
        "systemd_restart_unit"
            | "bluetooth_control"
            | "display_set_brightness"
            | "system_session_control"
            | "audio_set_volume"
            | "media_control"
            | "notify_send"
            | "clipboard_set"
            | "canvas_render_qml"
            | "canvas_pin"
            | "canvas_focus"
            | "canvas_open_file"
            | "canvas_dismiss"
            | "canvas_undo"
            | "canvas_annotate"
            | "canvas_clear_annotations"
            | "screen_capture"
            | "input_act"
            | "input_abort"
            | "input_resume"
            | "theme_set"
            | "hyprland_dispatch"
            | "holodeck_exec"
            | "holodeck_synthesize"
            | "holodeck_test_vm"
            | "holodeck_session_create"
            | "holodeck_session_exec"
            | "holodeck_session_destroy"
            | "intent_open_file"
            | "os_validate_adaptive_module"
            | "chip_create"
            | "chip_install"
            | "chip_verify"
            | "chip_remove"
            | "chip_export"
            | "orders_create"
            | "orders_run_now"
            | "orders_toggle"
            | "orders_delete"
            | "llm_set_config"
    )
}

fn theme_patch_from_json(patch_val: &Value) -> ThemePatch {
    ThemePatch {
        preset: patch_val
            .get("preset")
            .and_then(Value::as_str)
            .map(String::from),
        accent: patch_val
            .get("accent")
            .and_then(Value::as_str)
            .map(String::from),
        bg: patch_val
            .get("bg")
            .and_then(Value::as_str)
            .map(String::from),
        wallpaper_style: patch_val
            .get("wallpaper_style")
            .and_then(Value::as_str)
            .map(String::from),
        screensaver_style: patch_val
            .get("screensaver_style")
            .and_then(Value::as_str)
            .map(String::from),
        rounding: patch_val
            .get("rounding")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
        gaps_in: patch_val
            .get("gaps_in")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
        gaps_out: patch_val
            .get("gaps_out")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
        blur_enabled: patch_val.get("blur_enabled").and_then(Value::as_bool),
        preview_screensaver: false,
    }
}

fn parse_mcp_tool_descriptor_from_args(
    args: &Value,
    manifest: &isolinear_core::ChipManifest,
) -> Result<isolinear_core::McpToolDescriptor> {
    let raw = args.get("tool_descriptor").unwrap_or(args);
    let tool_name = raw
        .get("tool_name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            SensorError::InvalidRequest(
                "Creating an 'mcp_tool' chip requires 'tool_descriptor.tool_name'".to_string(),
            )
        })?;
    let description = raw
        .get("description")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&manifest.description);
    let input_schema = raw
        .get("input_schema")
        .cloned()
        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
    let runtime = raw
        .get("runtime")
        .and_then(Value::as_str)
        .unwrap_or("sh")
        .to_string();
    let allow_network = raw
        .get("allow_network")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let timeout_secs = raw
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .unwrap_or(20);
    let verifier_args = raw
        .get("verifier_args")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let verifier_expect_substring = raw
        .get("verifier_expect_substring")
        .and_then(Value::as_str)
        .map(String::from);
    let verifier_expect_json = raw
        .get("verifier_expect_json")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let desc = isolinear_core::McpToolDescriptor {
        tool_name: tool_name.to_string(),
        description: description.to_string(),
        input_schema,
        runtime,
        allow_network,
        timeout_secs,
        verifier_args,
        verifier_expect_substring,
        verifier_expect_json,
    };
    isolinear_core::validate_mcp_tool_descriptor(&desc)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))
}

fn evaluate_verifier_output(
    desc: &isolinear_core::McpToolDescriptor,
    out: &holodeck::SandboxOutput,
) -> Vec<String> {
    let mut failure_reasons = Vec::new();
    if out.exit_code != 0 {
        failure_reasons.push(format!("non-zero exit code ({})", out.exit_code));
    }
    if desc.verifier_expect_json && serde_json::from_str::<Value>(out.stdout.trim()).is_err() {
        failure_reasons
            .push("stdout is not valid JSON as required by verifier_expect_json".to_string());
    }
    if let Some(ref substr) = desc.verifier_expect_substring {
        if !out.stdout.contains(substr.as_str()) {
            failure_reasons.push(format!(
                "stdout did not contain required verifier_expect_substring '{substr}'"
            ));
        }
    }
    failure_reasons
}

/// Verifies an `mcp_tool` chip's live bytes (and [`isolinear_core::VerifierMark`] when required)
/// and stages those exact bytes into a fresh ephemeral directory for read-only `/chip` mounting.
fn stage_verified_mcp_tool_dir(
    rec: &isolinear_core::ChipRecord,
    desc: &isolinear_core::McpToolDescriptor,
    require_verified_mark: bool,
) -> Result<tempfile::TempDir> {
    let entry_bytes = std::fs::read(&rec.entrypoint_path).map_err(|e| {
        SensorError::ServiceUnavailable(format!(
            "Failed to read mcp_tool entrypoint '{}': {e}",
            rec.entrypoint_path
        ))
    })?;
    let desc_path =
        std::path::Path::new(&rec.chip_dir).join(isolinear_core::MCP_TOOL_DESCRIPTOR_FILE);
    let desc_bytes = std::fs::read(&desc_path).map_err(|e| {
        SensorError::ServiceUnavailable(format!(
            "Failed to read mcp_tool descriptor '{}': {e}",
            desc_path.display()
        ))
    })?;

    let live_entry_integrity = isolinear_core::format_integrity(&entry_bytes);
    let live_desc_integrity = isolinear_core::format_integrity(&desc_bytes);

    if live_entry_integrity != rec.computed_integrity
        || rec
            .manifest
            .integrity
            .as_deref()
            .is_some_and(|declared| declared != live_entry_integrity)
    {
        return Err(SensorError::InvalidRequest(format!(
            "Refusing to execute mcp_tool '{}' (chip '{}'): entrypoint SHA-256 changed on disk",
            desc.tool_name, rec.manifest.id
        )));
    }

    if require_verified_mark {
        let mark_valid = rec.verifier_mark.as_ref().is_some_and(|m| {
            m.verify(
                &rec.manifest.id,
                &desc.tool_name,
                &live_entry_integrity,
                &live_desc_integrity,
            )
        });
        if !mark_valid {
            return Err(SensorError::InvalidRequest(format!(
                "Refusing to execute mcp_tool '{}' (chip '{}'): VerifierMark missing or invalidated after tamper; re-run chip_verify",
                desc.tool_name, rec.manifest.id
            )));
        }
    }

    let staged = tempfile::Builder::new()
        .prefix("isolinear-mcptool-")
        .tempdir()
        .map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to stage mcp_tool sandbox dir: {e}"))
        })?;
    let staged_entry = staged.path().join(&rec.manifest.entrypoint);
    if let Some(parent) = staged_entry.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to create staged entrypoint dir: {e}"))
        })?;
    }
    std::fs::write(&staged_entry, &entry_bytes).map_err(|e| {
        SensorError::ServiceUnavailable(format!("Failed to stage mcp_tool entrypoint: {e}"))
    })?;
    std::fs::write(
        staged.path().join(isolinear_core::MCP_TOOL_DESCRIPTOR_FILE),
        &desc_bytes,
    )
    .map_err(|e| {
        SensorError::ServiceUnavailable(format!("Failed to stage mcp_tool descriptor: {e}"))
    })?;
    Ok(staged)
}

/// Executes an `mcp_tool` chip entrypoint inside a hermetic Bubblewrap Holodeck sandbox.
async fn execute_mcp_tool_in_holodeck(
    rec: &isolinear_core::ChipRecord,
    desc: &isolinear_core::McpToolDescriptor,
    tool_args: &Value,
    require_verified_mark: bool,
) -> Result<holodeck::SandboxOutput> {
    let args_json = serde_json::to_string(tool_args)?;
    if args_json.len() > 65_536 || args_json.contains('\0') {
        return Err(SensorError::InvalidRequest(
            "Dynamic MCP tool arguments exceed 64 KiB or contain NUL bytes".to_string(),
        ));
    }
    let staged = stage_verified_mcp_tool_dir(rec, desc, require_verified_mark)?;

    let guest_entry = format!("/chip/{}", rec.manifest.entrypoint);
    let command = if desc.runtime == "python3" {
        vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "exec python3 \"$1\"".to_string(),
            "--".to_string(),
            guest_entry,
        ]
    } else {
        vec!["/bin/sh".to_string(), guest_entry]
    };

    let mut env = std::collections::HashMap::new();
    env.insert("ISOLINEAR_TOOL_ARGS".to_string(), args_json);
    env.insert("ISOLINEAR_CHIP_ID".to_string(), rec.manifest.id.clone());
    env.insert("ISOLINEAR_TOOL_NAME".to_string(), desc.tool_name.clone());

    let timeout_secs = desc.timeout_secs.clamp(5, 60);
    let sandbox_cfg = holodeck::SandboxConfig {
        workspace: None,
        worktree: None,
        network: desc.allow_network,
        allow_wayland: false,
        env,
        ro_binds: vec![(
            staged.path().to_path_buf(),
            std::path::PathBuf::from("/chip"),
        )],
        rw_binds: Vec::new(),
        command,
        timeout_secs,
        limits: holodeck::ResourceLimits {
            max_output_bytes: 131_072,
            max_memory_mb: Some(512),
            max_cpu_secs: Some(timeout_secs),
            max_pids: Some(64),
        },
    };

    holodeck::run_sandbox(sandbox_cfg).await.map_err(|e| {
        SensorError::ServiceUnavailable(format!("Holodeck mcp_tool execution failed: {e}"))
    })
}

fn parse_chip_manifest_from_args(args: &Value) -> Result<isolinear_core::ChipManifest> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| SensorError::InvalidRequest("Missing 'id' argument".to_string()))?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| SensorError::InvalidRequest("Missing 'name' argument".to_string()))?;
    let kind_raw = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| SensorError::InvalidRequest("Missing 'kind' argument".to_string()))?;
    let kind = isolinear_core::ChipKind::parse(kind_raw)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
    let description = args
        .get("description")
        .and_then(Value::as_str)
        .ok_or_else(|| SensorError::InvalidRequest("Missing 'description' argument".to_string()))?;
    let author = args
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("isolinear-operator");
    let version = args
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("1.0.0");
    let entrypoint = args
        .get("entrypoint")
        .and_then(Value::as_str)
        .unwrap_or_else(|| kind.default_entrypoint());
    let tags = args
        .get("tags")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        });
    let nixpkgs_packages = args
        .get("nixpkgs_packages")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        });

    Ok(isolinear_core::ChipManifest {
        id: id.to_string(),
        name: name.to_string(),
        version: version.to_string(),
        kind,
        description: description.to_string(),
        author: author.to_string(),
        tags,
        entrypoint: entrypoint.to_string(),
        nixpkgs_packages,
        integrity: None,
    })
}

fn parse_resource_limits(args: &Value) -> holodeck::ResourceLimits {
    holodeck::ResourceLimits {
        max_output_bytes: args
            .get("max_output_bytes")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(holodeck::DEFAULT_MAX_OUTPUT_BYTES),
        max_memory_mb: args.get("max_memory_mb").and_then(Value::as_u64),
        max_cpu_secs: args.get("max_cpu_secs").and_then(Value::as_u64),
        max_pids: args.get("max_pids").and_then(Value::as_u64),
    }
}

/// Validates whether a systemd unit may be restarted via MCP `systemd_restart_unit`.
///
/// Enforces strict unit identifier syntax, limits restarts to `.service`, `.socket`, and `.timer`
/// units, and blocks critical boot/session/security infrastructure units.
#[must_use]
pub fn is_unit_allowed_for_restart(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.starts_with('-') {
        return false;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | ':'))
    {
        return false;
    }

    let valid_suffix = std::path::Path::new(trimmed)
        .extension()
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("service")
                || ext.eq_ignore_ascii_case("socket")
                || ext.eq_ignore_ascii_case("timer")
        });
    if !valid_suffix {
        return false;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("user@") || lower.starts_with("systemd-cryptsetup@") {
        return false;
    }

    let blocked = [
        "dbus.service",
        "dbus.socket",
        "dbus-broker.service",
        "systemd-logind.service",
        "systemd-udevd.service",
        "systemd-journald.service",
        "systemd-journald.socket",
        "systemd-networkd.service",
        "polkit.service",
        "greetd.service",
        "display-manager.service",
        "sshd.service",
        "nix-daemon.service",
        "nix-daemon.socket",
    ];
    !blocked.contains(&lower.as_str())
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}... [truncated]", &s[..end])
}

fn validate_workspace_path_str(ws: &str) -> Result<std::path::PathBuf> {
    isolinear_core::path::validate_workspace_path(std::path::Path::new(ws))
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))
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
        Tool {
            name: "bluetooth_get_status".to_string(),
            description: "Query BlueZ over D-Bus for Bluetooth adapters, radio power state, and paired/connected peripheral devices."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "bluetooth_control".to_string(),
            description: "Control Bluetooth radio power, trigger discovery scans, or connect/disconnect paired peripherals via BlueZ D-Bus."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["power_on", "power_off", "scan", "connect", "disconnect"],
                        "description": "Bluetooth operation to perform"
                    },
                    "device": {
                        "type": "string",
                        "description": "Target device name, alias, or MAC address (required for 'connect' and 'disconnect')"
                    }
                }
            }),
        },
    ]
}

fn display_and_system_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "display_get_brightness".to_string(),
            description: "Read current hardware display backlight brightness levels natively from Linux sysfs."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "display_set_brightness".to_string(),
            description: "Adjust hardware display backlight brightness to an absolute percentage (0-100) or relative delta (e.g. -15 or +20)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "percentage": {
                        "type": "number",
                        "description": "Absolute brightness percentage from 0 to 100"
                    },
                    "delta": {
                        "type": "number",
                        "description": "Relative brightness adjustment in percentage points (e.g. -15 or +10)"
                    },
                    "device": {
                        "type": "string",
                        "description": "Optional specific sysfs backlight device name"
                    }
                }
            }),
        },
        Tool {
            name: "system_get_health".to_string(),
            description: "Read live system uptime, CPU load averages, RAM/swap utilization, and hardware thermal sensors (hwmon/thermal_zone)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "system_session_control".to_string(),
            description: "Lock the graphical session or invoke logind power states (suspend, reboot, poweroff require confirm=true)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["lock", "suspend", "reboot", "poweroff"],
                        "description": "Session or power action to perform"
                    },
                    "confirm": {
                        "type": "boolean",
                        "description": "Must be true to authorize disruptive actions (suspend, reboot, poweroff)"
                    }
                }
            }),
        },
    ]
}

fn desktop_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "notify_send".to_string(),
            description:
                "Send a native desktop notification via org.freedesktop.Notifications D-Bus."
                    .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["summary"],
                "properties": {
                    "summary": {
                        "type": "string",
                        "description": "Notification title/summary"
                    },
                    "body": {
                        "type": "string",
                        "description": "Optional notification body text"
                    },
                    "urgency": {
                        "type": "string",
                        "enum": ["low", "normal", "critical"],
                        "description": "Notification urgency level (default: 'normal')"
                    },
                    "timeout_ms": {
                        "type": "integer",
                        "description": "Display timeout in milliseconds (default: 5000)"
                    }
                }
            }),
        },
        Tool {
            name: "clipboard_get".to_string(),
            description: "Read current UTF-8 text from the Wayland clipboard (bounded to 64 KiB)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "clipboard_set".to_string(),
            description: "Copy UTF-8 text into the Wayland clipboard (bounded to 64 KiB)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "Text to place on the clipboard"
                    }
                }
            }),
        },
    ]
}

#[allow(clippy::too_many_lines)]
fn canvas_and_theme_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "canvas_render_qml".to_string(),
            description: "Synthesize, validate, and hot-load a native Wayland Quickshell QML panel, live schematic, dashboard, or screensaver in under 2 seconds (with automatic LIFO undo snapshot)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "Safe slug identifier (e.g. 'system-schematic', 'screensaver')"
                    },
                    "title": {
                        "type": "string",
                        "description": "Display title shown in the dynamic canvas header"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["panel", "schematic", "dashboard", "screensaver"],
                        "description": "Canvas surface kind (default: 'panel')"
                    },
                    "qml_source": {
                        "type": "string",
                        "description": "Pure declarative QtQuick QML source (no Process/Quickshell.Io). Declare `property var liveTelemetry: ({})` to read reactive camelCase host telemetry: `cpuLoad` (1m load avg), `memUsedPct` (0..100), `memUsedMb`, `memTotalMb`, `maxTempC` (-1 if none), `uptimeSecs`, `battery` (0..100), `acOnline`, `audioVol` (0.0..1.5), `audioMuted`, `brightness` (-1 if none, else 0..100), `btConnected`, `workspace` (int), `netState`, `netIface`, `netIp`, `alertLevel` ('nominal'|'yellow'), `alertSummary`, `failedUnits`, `clockTime`, `themeAccent`, `themeBg`, `themeSurface`, `themeText`, `themeMuted`. Declare `property var canvasData: ({})` to read structured JSON bound via `data` or `canvas_open_file`. Declare `property var hmiBridge: null` for safe allowlisted OS-control dials (`busy`, `lastAction`, `lastStatus`, `lastError`; methods: `setVolume(0..1.5)`, `toggleMute()`, `setBrightness(1..100)`, `media('play_pause'|'next'|'previous'|'stop')`, `setTheme('abyssal_cyan'|'warp_amber'|'nebula_violet'|'emerald_matrix'|'minimal_mono')`, `switchWorkspace(n)`, `toggleBluetooth(bool)`, `lockScreen()`, `notify(summary, body)`, `pinPanel(id, pinned)`, `focusPanel(id)`, `callTool(tool, args)`)."
                    },
                    "template": {
                        "type": "string",
                        "enum": ["system_schematic", "network_schematic", "control_console", "streaming_console", "data_inspector", "starfield", "orbital_clock", "telemetry_matrix", "minimal"],
                        "description": "Optional built-in QML template to render instead of raw qml_source (use 'control_console' or 'streaming_console' for interactive Barkley HMI panels, or 'data_inspector' for structured JSON/CSV tables bound via `data`)"
                    },
                    "data": {
                        "type": "object",
                        "description": "Optional structured JSON object persisted alongside the panel and injected into QML as `property var canvasData`"
                    },
                    "pin": {
                        "type": "boolean",
                        "description": "Optional: pin (true) or unpin (false) this panel in the multi-panel Quickshell dock (up to 3 simultaneous pinned panels)"
                    }
                }
            }),
        },
        Tool {
            name: "canvas_list_panels".to_string(),
            description: "List saved dynamic QML panels, active panel, simultaneously pinned panels, bound canvasData, active screensaver, and undo snapshot depth."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "canvas_pin".to_string(),
            description: "Pin or unpin a saved dynamic QML panel so up to 3 panels remain visible simultaneously side-by-side in the Quickshell Multi-Panel Canvas Dock."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "Saved panel slug identifier to pin or unpin"
                    },
                    "pinned": {
                        "type": "boolean",
                        "description": "True to pin in the multi-panel dock, false to unpin (default: true)"
                    }
                }
            }),
        },
        Tool {
            name: "canvas_focus".to_string(),
            description: "Switch focus to an existing saved dynamic QML panel and display it on the Wayland canvas."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "Saved panel slug identifier to focus"
                    }
                }
            }),
        },
        Tool {
            name: "canvas_open_file".to_string(),
            description: "Magic File Opening: safely inspect a CSV, TSV, JSON, JSONL, Markdown, log, config, or binary file in pure Rust (zero code execution on untrusted downloads) and materialize a live interactive Data Inspector QML panel bound to `canvasData` on the Wayland desktop (optionally pinned alongside other panels)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute user file path or file:// URI to inspect on the Dynamic Canvas"
                    },
                    "pin": {
                        "type": "boolean",
                        "description": "When true, pin the generated Data Inspector panel alongside existing pinned panels"
                    },
                    "title": {
                        "type": "string",
                        "description": "Optional custom title for the Data Inspector panel"
                    }
                }
            }),
        },
        Tool {
            name: "canvas_dismiss".to_string(),
            description: "Dismiss the active dynamic QML canvas panel or screensaver preview, optionally removing a saved panel by id."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "remove_id": {
                        "type": "string",
                        "description": "Optional saved panel slug to delete from disk"
                    }
                }
            }),
        },
        Tool {
            name: "canvas_undo".to_string(),
            description: "Atomically revert the most recent live canvas QML or theme/screensaver change in LIFO order and hot-reload Quickshell and Hyprland."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "theme_get".to_string(),
            description: "Read the active live ISOLinear visual theme, wallpaper style, screensaver style, and Hyprland aesthetic settings."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        Tool {
            name: "theme_set".to_string(),
            description: "Live hot-reload visual theme palette, wallpaper style, screensaver style, and Hyprland borders/rounding/gaps/blur (recorded for instant undo)."
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "preset": {
                        "type": "string",
                        "enum": ["abyssal_cyan", "warp_amber", "nebula_violet", "emerald_matrix", "minimal_mono"],
                        "description": "Optional curated visual preset"
                    },
                    "accent": {
                        "type": "string",
                        "description": "Optional primary accent hex color (#RRGGBB)"
                    },
                    "bg": {
                        "type": "string",
                        "description": "Optional background hex color (#RRGGBB)"
                    },
                    "wallpaper_style": {
                        "type": "string",
                        "enum": ["grid", "starfield", "orbital", "minimal"],
                        "description": "Desktop backdrop style"
                    },
                    "screensaver_style": {
                        "type": "string",
                        "enum": ["starfield", "orbital_clock", "telemetry_matrix", "minimal"],
                        "description": "Live screensaver QML style"
                    },
                    "rounding": {
                        "type": "integer",
                        "description": "Hyprland window corner rounding (0..24)"
                    },
                    "gaps_in": {
                        "type": "integer",
                        "description": "Hyprland inner window gaps (0..32)"
                    },
                    "gaps_out": {
                        "type": "integer",
                        "description": "Hyprland outer gaps (0..48)"
                    },
                    "blur_enabled": {
                        "type": "boolean",
                        "description": "Enable or disable compositor background blur"
                    },
                    "preview_screensaver": {
                        "type": "boolean",
                        "description": "Immediately open a live preview of the updated screensaver"
                    }
                }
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
            description: "Set volume level (0.0 to 1.5) or mute state for the default PipeWire audio sink, or adjust player volume directly over D-Bus."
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
                    },
                    "player": {
                        "type": "string",
                        "description": "Optional MPRIS player name (e.g. 'spotify', 'firefox') to adjust player volume directly over D-Bus instead of global sink volume"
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
                        "description": "Dispatch command (e.g. 'workspace 2', 'exec kitty', 'close', 'fullscreen', 'float', 'movefocus r', 'movewindow u')"
                    }
                }
            }),
        },
    ]
}

#[allow(clippy::too_many_lines)]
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
                    "profile": {
                        "type": "string",
                        "description": "Optional declarative sandbox profile name from /etc/holodeck/profiles.json"
                    },
                    "workspace": {
                        "type": "string",
                        "description": "Optional host directory path to mount as /workspace"
                    },
                    "worktree_repo": {
                        "type": "string",
                        "description": "Optional host Git repository path. When provided, holodeck provisions a throwaway Git worktree for /workspace and cleans it up upon exit."
                    },
                    "worktree_ref": {
                        "type": "string",
                        "description": "Optional git commit, branch, or tag to checkout in the ephemeral worktree (default: 'HEAD')"
                    },
                    "capture_diff": {
                        "type": "boolean",
                        "description": "Whether to capture git diff of changes made in the worktree before cleanup (default: true)"
                    },
                    "network": {
                        "type": "boolean",
                        "description": "Whether to allow outbound network connectivity (default: false)"
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "description": "Maximum execution duration in seconds (default: 120 or profile timeout)"
                    },
                    "max_memory_mb": {
                        "type": "integer",
                        "description": "Optional virtual memory cap in MiB (ulimit -v)"
                    },
                    "max_cpu_secs": {
                        "type": "integer",
                        "description": "Optional CPU time cap in seconds (ulimit -t)"
                    },
                    "max_pids": {
                        "type": "integer",
                        "description": "Optional max process count cap (ulimit -u)"
                    },
                    "max_output_bytes": {
                        "type": "integer",
                        "description": "Maximum captured bytes per stdout/stderr stream (default: 1048576)"
                    },
                    "env": {
                        "type": "object",
                        "description": "Optional environment variables to inject into the sandbox"
                    }
                }
            }),
        },
        Tool {
            name: "holodeck_synthesize".to_string(),
            description: "Synthesize a declarative Nix environment (`shell.nix`) for requested packages and execute inside an ephemeral Bubblewrap (`bwrap`) container without polluting the host.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["packages"],
                "properties": {
                    "packages": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Nixpkgs package attribute names to provision (e.g. ['python3', 'jq', 'ripgrep'])"
                    },
                    "command": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional command and arguments to execute inside the synthesized environment"
                    },
                    "workspace": {
                        "type": "string",
                        "description": "Optional host directory path to mount as /workspace"
                    },
                    "persist_shell_nix": {
                        "type": "boolean",
                        "description": "Whether to write the synthesized shell.nix to the host workspace (default: false)"
                    },
                    "network": {
                        "type": "boolean",
                        "description": "Whether to allow outbound network connectivity (default: false)"
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "description": "Maximum execution duration in seconds (default: 120)"
                    },
                    "flake_ref": {
                        "type": "string",
                        "description": "Optional nixpkgs flake input reference for flake-pinned nix print-dev-env resolution"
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
        Tool {
            name: "holodeck_session_create".to_string(),
            description: "Allocate a stateful multi-step detached Git worktree session so commands and edits persist across turns without touching the host repo.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["repo_path"],
                "properties": {
                    "repo_path": {
                        "type": "string",
                        "description": "Validated host Git repository path"
                    },
                    "commit_ish": {
                        "type": "string",
                        "description": "Optional commit, branch, or tag reference to checkout (default: 'HEAD')"
                    }
                }
            }),
        },
        Tool {
            name: "holodeck_session_exec".to_string(),
            description: "Execute a Bubblewrap-sandboxed command inside an active stateful Holodeck worktree session.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["session_id", "command"],
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Active worktree session identifier returned by holodeck_session_create"
                    },
                    "command": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Command and arguments to execute inside the session worktree"
                    },
                    "network": { "type": "boolean" },
                    "timeout_secs": { "type": "integer" },
                    "max_memory_mb": { "type": "integer" },
                    "max_cpu_secs": { "type": "integer" },
                    "max_pids": { "type": "integer" },
                    "max_output_bytes": { "type": "integer" },
                    "env": { "type": "object" }
                }
            }),
        },
        Tool {
            name: "holodeck_session_diff".to_string(),
            description: "Inspect the cumulative unified git diff of an active stateful Holodeck worktree session without destroying it.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["session_id"],
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Active worktree session identifier"
                    }
                }
            }),
        },
        Tool {
            name: "holodeck_session_destroy".to_string(),
            description: "Capture the final unified diff and cleanly remove a stateful Holodeck worktree session.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["session_id"],
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Active worktree session identifier"
                    }
                }
            }),
        },
        Tool {
            name: "intent_open_file".to_string(),
            description: "Detect a file's MIME type via magic bytes, resolve native or binary-cached nixpkgs#<pkg> capability, optionally sandbox-preview untrusted downloads in Holodeck, and return a declarative Nix promotion snippet.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute user file path or file:// URI to inspect or open"
                    },
                    "sandbox": {
                        "type": "boolean",
                        "description": "Force Bubblewrap Holodeck sandbox isolation (default: auto-enabled for ~/Downloads and /tmp)"
                    },
                    "trust": {
                        "type": "boolean",
                        "description": "Explicitly trust an untrusted download path to open outside Holodeck"
                    },
                    "execute": {
                        "type": "boolean",
                        "description": "When true, execute the sandbox preview or launch the resolved handler (default: false dry-run plan)"
                    },
                    "render_canvas": {
                        "type": "boolean",
                        "description": "When true, render an interactive Data Inspector QML panel bound to the file's structured contents on the Dynamic Canvas"
                    },
                    "pin": {
                        "type": "boolean",
                        "description": "Optional: when render_canvas is true, pin the generated Data Inspector panel in the multi-panel dock"
                    }
                }
            }),
        },
    ]
}

fn workspace_and_os_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "fs_list".to_string(),
            description: "List files and subdirectories inside a validated user workspace (~/Downloads, ~/Documents, ~/git, etc.; excludes protected credentials).".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute validated directory path to list"
                    },
                    "max_entries": {
                        "type": "integer",
                        "description": "Maximum entries to return (default: 100, max: 200)"
                    }
                }
            }),
        },
        Tool {
            name: "fs_read".to_string(),
            description: "Read bounded UTF-8 text from a validated user workspace file (max 64 KiB; rejects credentials and binary files).".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute validated file path to read"
                    },
                    "start_line": {
                        "type": "integer",
                        "description": "1-based starting line number (default: 1)"
                    },
                    "max_lines": {
                        "type": "integer",
                        "description": "Maximum lines to read (default: 200, max: 500)"
                    }
                }
            }),
        },
        Tool {
            name: "nix_search".to_string(),
            description: "Search binary-cached nixpkgs packages by name or description via `nix search nixpkgs <query> --json`.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Package keyword or name to search in nixpkgs"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum package results to return (default: 15, max: 25)"
                    }
                }
            }),
        },
        Tool {
            name: "os_validate_adaptive_module".to_string(),
            description: "Pre-flight validate a proposed declarative NixOS module (`modules/adaptive/<name>.nix`) inside a detached Git worktree of the OS flake (`nix-instantiate --parse` -> `git add` -> `nix flake check --no-build` -> optional dry-build / MicroVM boot test) without modifying the host repo.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["flake_dir", "module_name", "nix_source"],
                "properties": {
                    "flake_dir": {
                        "type": "string",
                        "description": "Validated host path to the ISOLinear OS flake repository"
                    },
                    "module_name": {
                        "type": "string",
                        "description": "Target filename under modules/adaptive/ (e.g. 'pkg-blender.nix')"
                    },
                    "nix_source": {
                        "type": "string",
                        "description": "Complete declarative NixOS module expression"
                    },
                    "run_dry_build": {
                        "type": "boolean",
                        "description": "Also run workstation toplevel dry-build against the modified worktree (default: false)"
                    },
                    "run_vm_test": {
                        "type": "boolean",
                        "description": "Also boot the modified flake inside a headless QEMU MicroVM via Holodeck (default: false)"
                    }
                }
            }),
        },
    ]
}

fn chip_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "chip_search".to_string(),
            description: "Searches installed and registry Isolinear Chips (shareable QML panels, screensavers, themes, adaptive NixOS modules, and dynamic mcp_tool capabilities) by keyword or kind.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Optional keyword query matching chip id, name, description, author, tags, or packages"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["qml_panel", "screensaver", "theme", "adaptive_module", "mcp_tool", "bundle"],
                        "description": "Optional filter by Isolinear Chip category"
                    },
                    "registry_dir": {
                        "type": "string",
                        "description": "Optional validated local registry directory to include in search"
                    },
                    "include_remote": {
                        "type": "boolean",
                        "description": "When true, fetches the live community chips/index.json (cached locally with graceful offline fallback)"
                    },
                    "index_url": {
                        "type": "string",
                        "description": "Optional explicit HTTPS or file:// URL for a community chips/index.json registry"
                    }
                }
            }),
        },
        chip_create_tool(),
        Tool {
            name: "chip_install".to_string(),
            description: "Verifies SHA-256 integrity and safety of an Isolinear Chip (by registry id, path, or github:owner/repo#id), installs it locally, and optionally activates QML panels, screensavers, or themes immediately. Installed mcp_tool chips must pass chip_verify before registration.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["target"],
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Chip slug id in configured registries, validated local chip directory path, or github:owner/repo#id"
                    },
                    "registry_dir": {
                        "type": "string",
                        "description": "Optional validated registry directory to search when installing by id"
                    },
                    "activate": {
                        "type": "boolean",
                        "description": "If true (default), immediately hot-loads QML panels/screensavers/themes into the live Canvas"
                    }
                }
            }),
        },
        Tool {
            name: "chip_verify".to_string(),
            description: "Runs an installed mcp_tool Isolinear Chip inside a hermetic Bubblewrap Holodeck sandbox with its deterministic verifier_args, checks exit code 0 and output assertions, stamps a cryptographic VerifierMark bound to tool.sh + tool.json SHA-256 digests, and registers the tool live in sensor-array.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["chip_id"],
                "properties": {
                    "chip_id": {
                        "type": "string",
                        "description": "Installed mcp_tool chip slug identifier to verify and activate"
                    }
                }
            }),
        },
        Tool {
            name: "chip_remove".to_string(),
            description: "Uninstalls a locally installed Isolinear Chip by slug id, immediately unregistering any dynamic mcp_tool it provided.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["chip_id"],
                "properties": {
                    "chip_id": {
                        "type": "string",
                        "description": "Installed chip slug identifier to remove"
                    }
                }
            }),
        },
        chip_export_tool(),
    ]
}

fn chip_create_tool() -> Tool {
    Tool {
        name: "chip_create".to_string(),
        description: "Creates a new content-addressed Isolinear Chip (chip.toml, reproducible flake.nix, SHA-256 digest, validated entrypoint asset, and optional tool.json for kind='mcp_tool'). Set install=true to write directly into the local chip library.".to_string(),
        input_schema: json!({
            "type": "object",
            "required": ["id", "name", "kind", "description", "content"],
            "properties": {
                "dest_dir": {
                    "type": "string",
                    "description": "Validated destination directory where the chip flake will be written (optional when install=true)"
                },
                "install": {
                    "type": "boolean",
                    "description": "If true, installs the created chip into the operator's local chip library immediately (mcp_tool chips still require chip_verify before activation)"
                },
                "id": { "type": "string", "description": "Unique lowercase slug identifier" },
                "name": { "type": "string", "description": "Human-readable chip title" },
                "kind": {
                    "type": "string",
                    "enum": ["qml_panel", "screensaver", "theme", "adaptive_module", "mcp_tool", "bundle"]
                },
                "description": { "type": "string", "description": "Concise description of the chip" },
                "content": { "type": "string", "description": "Validated entrypoint source content (QML, theme JSON, NixOS module, or sh/python3 script for mcp_tool reading JSON arguments from $ISOLINEAR_TOOL_ARGS)" },
                "author": { "type": "string", "description": "Author name or handle" },
                "version": { "type": "string", "description": "Semantic version (default: '1.0.0')" },
                "entrypoint": { "type": "string", "description": "Relative entrypoint filename (defaults to tool.sh for mcp_tool)" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "nixpkgs_packages": { "type": "array", "items": { "type": "string" } },
                "tool_descriptor": {
                    "type": "object",
                    "description": "Required when kind='mcp_tool': defines dynamic MCP tool name (must not use reserved built-in prefixes), JSON input_schema, runtime ('sh' or 'python3'), allow_network (default false), timeout_secs (5..=60), and deterministic verifier assertions.",
                    "required": ["tool_name"],
                    "properties": {
                        "tool_name": { "type": "string", "description": "Lowercase snake_case MCP tool name (3..=48 chars, must not shadow built-in prefixes)" },
                        "description": { "type": "string", "description": "Tool description shown in tools/list (defaults to chip description)" },
                        "input_schema": { "type": "object", "description": "JSON Schema object for tool parameters" },
                        "runtime": { "type": "string", "enum": ["sh", "python3"], "description": "Sandbox runtime (default: 'sh')" },
                        "allow_network": { "type": "boolean", "description": "Grant outbound network inside Bubblewrap (default: false, offline)" },
                        "timeout_secs": { "type": "integer", "description": "Execution timeout in seconds (5..=60, default: 20)" },
                        "verifier_args": { "type": "object", "description": "JSON arguments passed via $ISOLINEAR_TOOL_ARGS during chip_verify" },
                        "verifier_expect_substring": { "type": "string", "description": "Optional substring required in stdout during chip_verify" },
                        "verifier_expect_json": { "type": "boolean", "description": "If true, stdout during chip_verify must parse as valid JSON" }
                    }
                }
            }
        }),
    }
}

fn chip_export_tool() -> Tool {
    Tool {
        name: "chip_export".to_string(),
        description: "Exports an existing live QML panel, screensaver, theme JSON, or adaptive NixOS module file into a shareable, content-addressed Isolinear Chip flake.".to_string(),
        input_schema: json!({
            "type": "object",
            "required": ["source_file", "dest_dir", "id", "name", "kind", "description"],
            "properties": {
                "source_file": {
                    "type": "string",
                    "description": "Path to an existing workspace file or live ISOLinear canvas/theme asset"
                },
                "dest_dir": {
                    "type": "string",
                    "description": "Validated destination directory for the exported chip flake"
                },
                "id": { "type": "string", "description": "Unique lowercase slug identifier" },
                "name": { "type": "string", "description": "Human-readable chip title" },
                "kind": {
                    "type": "string",
                    "enum": ["qml_panel", "screensaver", "theme", "adaptive_module", "bundle"]
                },
                "description": { "type": "string", "description": "Concise description of the exported chip" },
                "author": { "type": "string" },
                "version": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" } }
            }
        }),
    }
}

fn vision_and_input_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "screen_capture".to_string(),
            description: "Captures the live Wayland screen (or active window / region) as a PNG for multimodal visual inspection. Automatically blocked when hyprlock or a credential/Polkit/password-manager window is active.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "active_window_only": {
                        "type": "boolean",
                        "description": "Crop capture to the currently focused Hyprland window (default: false)"
                    },
                    "include_base64": {
                        "type": "boolean",
                        "description": "Include base64-encoded PNG data for multimodal LLM vision inspection (default: true)"
                    },
                    "region": {
                        "type": "object",
                        "description": "Optional explicit pixel region {x, y, width, height}",
                        "properties": {
                            "x": { "type": "integer" },
                            "y": { "type": "integer" },
                            "width": { "type": "integer" },
                            "height": { "type": "integer" }
                        },
                        "required": ["x", "y", "width", "height"]
                    }
                }
            }),
        },
        Tool {
            name: "canvas_annotate".to_string(),
            description: "Draws live click-through visual highlights, callout boxes, directional arrows, and spotlights directly on top of running Wayland windows to guide the operator.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["annotations"],
                "properties": {
                    "annotations": {
                        "type": "array",
                        "description": "List of 1..=16 screen annotations",
                        "items": {
                            "type": "object",
                            "required": ["kind", "x", "y"],
                            "properties": {
                                "kind": { "type": "string", "enum": ["box", "callout", "arrow", "spotlight"] },
                                "x": { "type": "integer" },
                                "y": { "type": "integer" },
                                "width": { "type": "integer" },
                                "height": { "type": "integer" },
                                "to_x": { "type": "integer" },
                                "to_y": { "type": "integer" },
                                "label": { "type": "string" },
                                "color": { "type": "string", "description": "Optional #RRGGBB override" }
                            }
                        }
                    },
                    "summary": { "type": "string", "description": "Short guidance caption displayed at bottom of overlay" },
                    "ttl_secs": { "type": "integer", "description": "Auto-dismiss timeout in seconds (2..=120, default: 15)" }
                }
            }),
        },
        Tool {
            name: "canvas_clear_annotations".to_string(),
            description: "Dismisses all active live on-screen visual annotations immediately.".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        Tool {
            name: "input_act".to_string(),
            description: "Opt-in GUI fallback for driving legacy third-party Wayland apps that lack native D-Bus/MCP/CLI APIs (move, click, type, key, scroll). Always prefer native OS MCP tools first. Strictly blocked on lockscreens, Polkit/credential prompts, or when the operator kill-switch is engaged.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["move", "click", "type", "key", "scroll"] },
                    "x": { "type": "integer", "description": "Target X coordinate in logical pixels" },
                    "y": { "type": "integer", "description": "Target Y coordinate in logical pixels" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"], "description": "Mouse button for click (default: left)" },
                    "double": { "type": "boolean", "description": "Double-click if true" },
                    "text": { "type": "string", "description": "Printable text to type (max 500 chars)" },
                    "combo": { "type": "string", "description": "Key or chord name (e.g. 'Return', 'Escape', 'Ctrl+c', 'Super+Space')" },
                    "delta_y": { "type": "integer", "description": "Vertical scroll clicks (-20..=20)" }
                }
            }),
        },
        Tool {
            name: "input_abort".to_string(),
            description: "Engages the emergency GUI automation kill-switch immediately and clears active annotations.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "reason": { "type": "string" }
                }
            }),
        },
        Tool {
            name: "input_resume".to_string(),
            description: "Clears the GUI automation kill-switch after explicit operator approval.".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
    ]
}

fn standing_order_tools() -> Vec<Tool> {
    vec![
        orders_create_tool(),
        Tool {
            name: "orders_list".to_string(),
            description: "Lists all durable Standing Orders with their enabled status, schedule, last observation, trigger count, and active/triggered counts.".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        Tool {
            name: "orders_run_now".to_string(),
            description: "Immediately evaluates a Standing Order against live Sensor Array tools, stamps its verifier check digest into timeline.db, and fires its action if triggered.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string", "description": "Standing order slug identifier" },
                    "bypass_cooldown": {
                        "type": "boolean",
                        "description": "Bypass cooldown window during manual evaluation (default: true)"
                    }
                }
            }),
        },
        Tool {
            name: "orders_toggle".to_string(),
            description: "Enables or pauses an existing Standing Order without deleting it.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id", "enabled"],
                "properties": {
                    "id": { "type": "string", "description": "Standing order slug identifier" },
                    "enabled": { "type": "boolean", "description": "True to activate background watching, false to pause" }
                }
            }),
        },
        Tool {
            name: "orders_delete".to_string(),
            description: "Permanently deletes a Standing Order by slug identifier.".to_string(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string", "description": "Standing order slug identifier" }
                }
            }),
        },
    ]
}

fn orders_create_tool() -> Tool {
    Tool {
        name: "orders_create".to_string(),
        description: "Creates or updates a durable, verifier-gated Standing Order evaluated deterministically in the background by sensor-array (zero LLM tokens per poll). Allowed check tools: read-only built-ins (`system_get_health` -> `memory.used_percent`, `load_average.one_min`, `thermals.0.temp_celsius`, `uptime_secs`; `power_get_status` -> `percentage`; `network_get_status`; `systemd_list_units`; `systemd_get_unit_status`; `audio_get_status`; `display_get_brightness`; `bluetooth_get_status`; `hyprland_get_workspaces`; `hyprland_get_windows`; `timeline_query`; `theme_get`; `canvas_list_panels`) OR any runtime-verified dynamic `mcp_tool` chip (e.g. `disk_usage_analyzer` -> `mounts.2.used_pct`).".to_string(),
        input_schema: json!({
            "type": "object",
            "required": ["id", "name", "check", "condition", "action"],
            "properties": {
                "id": { "type": "string", "description": "Unique lowercase slug identifier (e.g. 'high-memory-watch')" },
                "name": { "type": "string", "description": "Human-readable standing order title" },
                "description": { "type": "string", "description": "Optional summary of intent" },
                "enabled": { "type": "boolean", "description": "Whether enabled immediately (default: true)" },
                "interval_secs": { "type": "integer", "description": "Check interval in seconds (10..=86400, default: 60)" },
                "cooldown_secs": { "type": "integer", "description": "Cooldown between repeated firings in seconds (0..=86400, default: 300)" },
                "check": {
                    "type": "object",
                    "required": ["kind", "tool_name"],
                    "properties": {
                        "kind": { "type": "string", "enum": ["mcp_tool"] },
                        "tool_name": { "type": "string", "description": "Allowlisted read-only built-in tool or verified dynamic mcp_tool chip name" },
                        "arguments": { "type": "object", "description": "Optional JSON arguments passed to the check tool" }
                    }
                },
                "condition": {
                    "type": "object",
                    "required": ["kind"],
                    "properties": {
                        "kind": {
                            "type": "string",
                            "enum": ["contains", "not_contains", "json_number_gt", "json_number_lt", "json_array_non_empty", "is_error"]
                        },
                        "needle": { "type": "string", "description": "Required for contains / not_contains" },
                        "case_insensitive": { "type": "boolean", "description": "Default: true" },
                        "path": { "type": "string", "description": "Dot-separated JSON path (e.g. 'memory.used_percent', 'mounts.2.used_pct') for json_number_gt/lt or json_array_non_empty" },
                        "threshold": { "type": "number", "description": "Numeric threshold for json_number_gt / json_number_lt" }
                    }
                },
                "action": {
                    "type": "object",
                    "required": ["kind"],
                    "properties": {
                        "kind": { "type": "string", "enum": ["notify", "canvas_annotate", "speak", "record_alert", "triage_prompt"] },
                        "summary": { "type": "string", "description": "Headline for notify / canvas_annotate (supports {order_name}, {order_id}, {observation})" },
                        "body": { "type": "string", "description": "Body text for notify (supports {order_name}, {order_id}, {observation})" },
                        "urgency": { "type": "string", "enum": ["low", "normal", "critical"] },
                        "label": { "type": "string", "description": "Callout label for canvas_annotate" },
                        "ttl_secs": { "type": "integer", "description": "Display TTL for canvas_annotate (5..=60, default: 15)" },
                        "message": { "type": "string", "description": "Message template for speak / record_alert" },
                        "title": { "type": "string", "description": "Diagnosis headline for triage_prompt (supports {order_name}, {order_id}, {observation})" },
                        "prompt": { "type": "string", "description": "Bounded read-only diagnostic prompt for triage_prompt that stages a reversible Approval Card via propose_action_card" },
                        "max_turns": { "type": "integer", "description": "Maximum LLM turns for triage_prompt (1..=6, default: 4)" }
                    }
                }
            }
        }),
    }
}

fn resolve_effective_llm_settings(
    cfg_path: &std::path::Path,
) -> (String, String, String, u64, Option<u64>, &'static str) {
    if let Some(persisted) = isolinear_core::load_llm_config_from(cfg_path) {
        return (
            persisted.provider,
            persisted.endpoint,
            persisted.model,
            persisted.timeout_secs,
            persisted.num_ctx,
            "config_file",
        );
    }
    let provider = std::env::var("ISOLINEAR_LLM_PROVIDER")
        .ok()
        .and_then(|raw| isolinear_core::normalize_llm_provider(&raw).ok())
        .unwrap_or_else(|| "ollama".to_string());
    let endpoint = std::env::var("ISOLINEAR_LLM_URL")
        .or_else(|_| std::env::var("OLLAMA_HOST"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| isolinear_core::default_endpoint_for_provider(&provider).to_string());
    let model = std::env::var("ISOLINEAR_LLM_MODEL")
        .or_else(|_| std::env::var("OLLAMA_MODEL"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| isolinear_core::default_model_for_provider(&provider).to_string());
    let timeout_secs = std::env::var("ISOLINEAR_LLM_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map_or(180, |v| v.clamp(15, 900));
    let num_ctx = std::env::var("ISOLINEAR_OLLAMA_NUM_CTX")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|v| v.clamp(4_096, 131_072));
    (
        provider,
        endpoint,
        model,
        timeout_secs,
        num_ctx,
        "environment",
    )
}

fn resolve_llm_api_key_value(cfg_path: &std::path::Path, provider: &str) -> Option<String> {
    isolinear_core::load_provider_api_key(cfg_path, provider).or_else(|| {
        std::env::var("ISOLINEAR_LLM_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .or_else(|| match provider {
                "anthropic" => std::env::var("ANTHROPIC_API_KEY").ok(),
                "gemini" => std::env::var("GEMINI_API_KEY")
                    .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                    .ok(),
                _ => std::env::var("OPENAI_API_KEY").ok(),
            })
            .filter(|k| !k.trim().is_empty())
    })
}

fn resolve_llm_api_key_present(cfg_path: &std::path::Path, provider: &str) -> bool {
    resolve_llm_api_key_value(cfg_path, provider).is_some()
}

fn extract_models_for_provider(provider: &str, val: &Value) -> Vec<String> {
    let mut models: Vec<String> = match provider {
        "ollama" => val
            .get("models")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("name").and_then(Value::as_str))
                    .map(String::from)
                    .collect()
            }),
        "openai" => val
            .get("data")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(Value::as_str))
                    .map(String::from)
                    .collect()
            }),
        "gemini" => val
            .get("models")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let n = m.get("name").and_then(Value::as_str)?;
                        Some(n.strip_prefix("models/").unwrap_or(n).to_string())
                    })
                    .collect()
            }),
        _ => Vec::new(),
    };
    models.sort();
    models.dedup();
    models
}

async fn probe_llm_models(
    provider: &str,
    endpoint: &str,
    api_key: Option<&str>,
) -> (bool, Vec<String>, Option<String>) {
    let base = endpoint.trim_end_matches('/');
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .build()
    else {
        return (
            false,
            Vec::new(),
            Some("Failed building HTTP client".to_string()),
        );
    };

    if provider == "anthropic" {
        return if api_key.is_some() {
            (
                true,
                vec![
                    "claude-sonnet-4-20250514".to_string(),
                    "claude-opus-4-20250514".to_string(),
                    "claude-haiku-4-5-20251001".to_string(),
                ],
                None,
            )
        } else {
            (
                false,
                Vec::new(),
                Some("Anthropic API key not configured".to_string()),
            )
        };
    }

    let url = match provider {
        "ollama" => format!("{base}/api/tags"),
        "openai" if base.ends_with("/v1") => format!("{base}/models"),
        "openai" => format!("{base}/v1/models"),
        "gemini" => {
            let Some(key) = api_key else {
                return (
                    false,
                    Vec::new(),
                    Some("Gemini API key not configured".to_string()),
                );
            };
            format!("{base}/v1beta/models?key={key}")
        }
        other => {
            return (
                false,
                Vec::new(),
                Some(format!("Unsupported provider '{other}'")),
            );
        }
    };

    let mut req = client.get(&url);
    if provider == "openai" {
        if let Some(key) = api_key {
            req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
        }
    }
    match req.send().await {
        Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
            Ok(val) => (true, extract_models_for_provider(provider, &val), None),
            Err(e) => (false, Vec::new(), Some(e.to_string())),
        },
        Ok(resp) => (
            false,
            Vec::new(),
            Some(format!(
                "{provider} endpoint returned HTTP {}",
                resp.status()
            )),
        ),
        Err(e) => (false, Vec::new(), Some(e.to_string())),
    }
}

fn llm_config_tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "llm_get_config".to_string(),
            description: "Returns the active Ship's Computer neural engine configuration (provider, endpoint, model, timeout, num_ctx, source, and whether an API key is configured; never exposes secrets).".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        Tool {
            name: "llm_set_config".to_string(),
            description: "Updates and persists the active neural engine provider, endpoint URL, model, timeout, or Ollama num_ctx in ~/.config/isolinear/llm.json. Takes effect immediately on the next prompt with zero Quickshell restart. Set reset=true to revert to environment defaults.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "provider": { "type": "string", "enum": ["ollama", "openai", "anthropic", "gemini"] },
                    "endpoint": { "type": "string", "description": "HTTP(S) base URL (e.g. 'http://192.168.1.50:11434')" },
                    "model": { "type": "string", "description": "Model name (e.g. 'gemma4:26b', 'qwen2.5-coder:latest')" },
                    "timeout_secs": { "type": "integer", "description": "Streaming timeout in seconds (15..=900)" },
                    "num_ctx": { "type": "integer", "description": "Optional Ollama num_ctx context window (4096..=131072)" },
                    "reset": { "type": "boolean", "description": "If true, removes custom llm.json and reverts to environment defaults" }
                }
            }),
        },
        Tool {
            name: "llm_list_models".to_string(),
            description: "Probes the configured (or specified) Ollama/OpenAI/Anthropic/Gemini endpoint and returns live connectivity status plus the list of available models.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "provider": { "type": "string", "enum": ["ollama", "openai", "anthropic", "gemini"] },
                    "endpoint": { "type": "string", "description": "Optional endpoint URL override to probe" }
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
                        "description": "Filter by exact event category (e.g. 'tool_execution', 'user_prompt', 'service_failure')"
                    },
                    "event_types": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Filter by any of the specified event categories (e.g. ['service_failure', 'service_recovery'])"
                    },
                    "action": {
                        "type": "string",
                        "description": "Filter by specific action or tool name (e.g. 'holodeck_exec', 'systemd_restart_unit')"
                    },
                    "search": {
                        "type": "string",
                        "description": "Semantic intent or full-text search across event action, tags, and details (e.g. 'build failure', 'network disconnect')"
                    },
                    "semantic": {
                        "type": "boolean",
                        "description": "Enable semantic intent expansion and BM25 relevance ranking (default: true)"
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
    } else if name.starts_with("bluetooth") {
        "bluetooth"
    } else if name.starts_with("power") {
        "power"
    } else if name.starts_with("display") {
        "display"
    } else if name.starts_with("system_") {
        "system"
    } else if name.starts_with("audio") || name.starts_with("media") {
        "media"
    } else if name.starts_with("notify") || name.starts_with("clipboard") {
        "desktop"
    } else if name.starts_with("canvas") || name.starts_with("theme") {
        "canvas"
    } else if name.starts_with("hyprland") {
        "hyprland"
    } else if name.starts_with("holodeck") {
        "holodeck"
    } else if name.starts_with("intent_") {
        "opener"
    } else if name.starts_with("fs_") || name.starts_with("nix_") || name.starts_with("os_") {
        "workspace"
    } else if name.starts_with("chip_") {
        "chips"
    } else if name.starts_with("screen_") {
        "vision"
    } else if name.starts_with("input_") {
        "input"
    } else if name.starts_with("orders_") {
        "standing_orders"
    } else if name.starts_with("llm_") {
        "llm"
    } else if name.starts_with("timeline") {
        "timeline"
    } else {
        "general"
    }
}

async fn fetch_chip_registry_index(
    url: &str,
) -> std::result::Result<isolinear_core::ChipRegistryIndex, String> {
    if let Some(file_path) = url.strip_prefix("file://") {
        let validated = isolinear_core::validate_workspace_path_str(file_path)
            .map_err(|e| format!("Blocked file:// chip index path: {e}"))?;
        let text = std::fs::read_to_string(&validated)
            .map_err(|e| format!("Failed reading chip index '{}': {e}", validated.display()))?;
        return serde_json::from_str::<isolinear_core::ChipRegistryIndex>(&text)
            .map_err(|e| format!("Invalid chip index JSON: {e}"));
    }
    if !url.starts_with("https://")
        && !url.starts_with("http://127.0.0.1")
        && !url.starts_with("http://localhost")
    {
        return Err(format!(
            "Refusing insecure remote chip index URL '{url}' (expected https:// or local file://)"
        ));
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| format!("Failed initializing HTTP client: {e}"))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed fetching community chip index: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Community chip index returned HTTP {}",
            resp.status()
        ));
    }
    resp.json::<isolinear_core::ChipRegistryIndex>()
        .await
        .map_err(|e| format!("Invalid community chip index JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canvas_render_qml_schema_documents_exact_live_telemetry_and_hmi_keys() {
        let tools = canvas_and_theme_tools();
        let render = tools
            .iter()
            .find(|t| t.name == "canvas_render_qml")
            .map_or_default(|t| t.input_schema.to_string());

        for required_key in [
            "cpuLoad",
            "memUsedPct",
            "memUsedMb",
            "memTotalMb",
            "maxTempC",
            "uptimeSecs",
            "battery",
            "acOnline",
            "audioVol",
            "audioMuted",
            "brightness",
            "btConnected",
            "workspace",
            "netState",
            "netIface",
            "netIp",
            "alertLevel",
            "alertSummary",
            "failedUnits",
            "clockTime",
            "themeAccent",
            "themeBg",
            "themeSurface",
            "themeText",
            "themeMuted",
            "hmiBridge",
            "canvasData",
            "data_inspector",
            "setVolume",
            "setTheme",
            "switchWorkspace",
            "pinPanel",
            "focusPanel",
        ] {
            assert!(
                render.contains(required_key),
                "canvas_render_qml schema missing documented key '{required_key}'"
            );
        }
    }
}
