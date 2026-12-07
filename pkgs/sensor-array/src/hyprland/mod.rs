//! Hyprland compositor IPC client for workspace and window control.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// Information about a Hyprland workspace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    /// Numeric workspace identifier.
    pub id: i64,
    /// Human-readable workspace name.
    pub name: String,
    /// Monitor output hosting this workspace.
    pub monitor: String,
    /// Number of managed windows currently inside this workspace.
    pub windows: u32,
    /// Whether this workspace is persistent.
    pub ispersistent: bool,
    /// Whether this workspace is currently active/focused.
    pub is_active: bool,
}

/// Information about an open Wayland window / client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Window {
    /// Window memory address / unique identifier in Hyprland.
    pub address: String,
    /// Window title.
    pub title: String,
    /// Window application class.
    pub class: String,
    /// Assigned workspace ID.
    pub workspace_id: i64,
    /// Assigned workspace name.
    pub workspace_name: String,
    /// Whether the window is currently floating.
    pub floating: bool,
    /// Process ID owning this window.
    pub pid: u32,
}

/// Client for communicating with the Hyprland IPC Unix domain socket.
#[derive(Debug, Clone, Default)]
pub struct HyprlandClient;

impl HyprlandClient {
    /// Creates a new `HyprlandClient`.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Discovers the path to Hyprland's request Unix domain socket (`.socket.sock`).
    pub fn discover_socket_path() -> Result<PathBuf> {
        // 1. Try $HYPRLAND_INSTANCE_SIGNATURE + $XDG_RUNTIME_DIR
        let xdg_runtime =
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", nix_uid()));

        if let Ok(sig) = std::env::var("HYPRLAND_INSTANCE_SIGNATURE") {
            let candidate = PathBuf::from(&xdg_runtime)
                .join("hypr")
                .join(sig)
                .join(".socket.sock");
            if candidate.exists() {
                return Ok(candidate);
            }
        }

        // 2. Scan $XDG_RUNTIME_DIR/hypr/*/ for .socket.sock
        let hypr_dir = PathBuf::from(&xdg_runtime).join("hypr");
        if hypr_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&hypr_dir) {
                for entry in entries.flatten() {
                    let sock = entry.path().join(".socket.sock");
                    if sock.exists() {
                        return Ok(sock);
                    }
                }
            }
        }

        Err(SensorError::ServiceUnavailable(
            "Hyprland IPC socket not found; is Hyprland running?".to_string(),
        ))
    }

    /// Sends a raw command to Hyprland's IPC socket and reads the entire response.
    pub async fn query_raw(cmd: &str) -> Result<String> {
        let sock_path = Self::discover_socket_path()?;
        let mut stream = UnixStream::connect(&sock_path).await.map_err(|e| {
            SensorError::Hyprland(format!(
                "Failed to connect to Hyprland socket at {}: {e}",
                sock_path.display()
            ))
        })?;

        stream.write_all(cmd.as_bytes()).await.map_err(|e| {
            SensorError::Hyprland(format!("Failed to write to Hyprland socket: {e}"))
        })?;

        // Hyprland closes connection or writes EOF after sending response
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.map_err(|e| {
            SensorError::Hyprland(format!("Failed to read from Hyprland socket: {e}"))
        })?;

        String::from_utf8(response)
            .map_err(|e| SensorError::Hyprland(format!("Hyprland response was invalid UTF-8: {e}")))
    }

    /// Fetches all workspaces currently open in Hyprland.
    pub async fn get_workspaces(&self) -> Result<Vec<Workspace>> {
        let active_id = Self::query_raw("j/activeworkspace")
            .await
            .ok()
            .and_then(|raw| {
                serde_json::from_str::<Value>(&raw)
                    .ok()?
                    .get("id")?
                    .as_i64()
            });

        let raw = Self::query_raw("j/workspaces").await?;
        let values: Vec<Value> = serde_json::from_str(&raw).map_err(|e| {
            SensorError::Hyprland(format!("Failed to parse workspaces JSON: {e}\nRaw: {raw}"))
        })?;

        let workspaces = values
            .into_iter()
            .map(|v| {
                let id = v.get("id").and_then(Value::as_i64).unwrap_or(0);
                Workspace {
                    id,
                    name: v
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    monitor: v
                        .get("monitor")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    windows: v
                        .get("windows")
                        .and_then(Value::as_u64)
                        .and_then(|w| u32::try_from(w).ok())
                        .unwrap_or(0),
                    ispersistent: v
                        .get("ispersistent")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    is_active: active_id == Some(id),
                }
            })
            .collect();

        Ok(workspaces)
    }

    /// Fetches all open client windows.
    pub async fn get_windows(&self) -> Result<Vec<Window>> {
        let raw = Self::query_raw("j/clients").await?;
        let values: Vec<Value> = serde_json::from_str(&raw).map_err(|e| {
            SensorError::Hyprland(format!("Failed to parse clients JSON: {e}\nRaw: {raw}"))
        })?;

        let windows = values
            .into_iter()
            .map(|v| {
                let ws = v.get("workspace");
                let workspace_id = ws
                    .and_then(|w| w.get("id"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let workspace_name = ws
                    .and_then(|w| w.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();

                Window {
                    address: v
                        .get("address")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    title: v
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    class: v
                        .get("class")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    workspace_id,
                    workspace_name,
                    floating: v.get("floating").and_then(Value::as_bool).unwrap_or(false),
                    pid: v
                        .get("pid")
                        .and_then(Value::as_u64)
                        .and_then(|p| u32::try_from(p).ok())
                        .unwrap_or(0),
                }
            })
            .collect();

        Ok(windows)
    }

    /// Executes a dispatch action against Hyprland.
    ///
    /// Supports Hyprland 0.56+ Lua dispatchers with strict sanitization and string escaping
    /// to prevent Lua code breakout or command injection.
    pub async fn dispatch(&self, command: &str) -> Result<String> {
        let trimmed = command.trim();

        let payload = if let Some(ws_arg) = trimmed.strip_prefix("workspace ") {
            let arg = ws_arg.trim();
            arg.parse::<i64>().map_or_else(
                |_| {
                    let escaped = escape_lua_string(arg);
                    format!("j/dispatch hl.dsp.focus({{ workspace = \"{escaped}\" }})")
                },
                |num| format!("j/dispatch hl.dsp.focus({{ workspace = {num} }})"),
            )
        } else if let Some(cmd_arg) = trimmed.strip_prefix("exec ") {
            let arg = cmd_arg.trim();
            if !is_allowed_hyprland_exec(arg) {
                return Err(SensorError::InvalidRequest(format!(
                    "Blocked Hyprland exec command '{arg}': only allowlisted desktop applications without shell metacharacters are permitted via hyprland_dispatch; use holodeck_exec for arbitrary command execution"
                )));
            }
            let escaped = escape_lua_string(arg);
            format!("j/dispatch hl.dsp.exec_cmd(\"{escaped}\")")
        } else if trimmed == "killactive" || trimmed == "close" {
            "j/dispatch hl.dsp.window.close()".to_string()
        } else if trimmed == "fullscreen" {
            "j/dispatch hl.dsp.window.fullscreen({ action = \"toggle\" })".to_string()
        } else if trimmed == "togglefloating" || trimmed == "float" {
            "j/dispatch hl.dsp.window.float({ action = \"toggle\" })".to_string()
        } else if let Some(move_arg) = trimmed.strip_prefix("movefocus ") {
            let arg = move_arg.trim();
            let escaped = escape_lua_string(arg);
            format!("j/dispatch hl.dsp.window.move_focus(\"{escaped}\")")
        } else if let Some(win_arg) = trimmed.strip_prefix("movewindow ") {
            let arg = win_arg.trim();
            let escaped = escape_lua_string(arg);
            format!("j/dispatch hl.dsp.window.move(\"{escaped}\")")
        } else if trimmed == "togglegroup" {
            "j/dispatch hl.dsp.group.toggle()".to_string()
        } else if let Some(grp_arg) = trimmed.strip_prefix("changegroupactive ") {
            let arg = grp_arg.trim();
            let escaped = escape_lua_string(arg);
            format!("j/dispatch hl.dsp.group.change_active(\"{escaped}\")")
        } else {
            return Err(SensorError::InvalidRequest(format!(
                "Unsupported Hyprland dispatch command: '{trimmed}'. Supported: workspace <N>, exec <cmd>, close, fullscreen, float, movefocus <dir>, movewindow <dir>, togglegroup, changegroupactive <b|f>"
            )));
        };

        let response = Self::query_raw(&payload).await?;
        if response.starts_with("error:") {
            Err(SensorError::Hyprland(response))
        } else {
            Ok(response)
        }
    }

    /// Applies validated live compositor aesthetic keywords (border colors, rounding, gaps, blur)
    /// directly via Hyprland's IPC socket with zero restarts.
    pub async fn apply_live_aesthetics(
        &self,
        active_hex: &str,
        inactive_hex: &str,
        rounding: u32,
        gaps_in: u32,
        gaps_out: u32,
        blur_enabled: bool,
    ) -> Result<()> {
        let active_rgb = active_hex.trim().trim_start_matches('#');
        let inactive_rgb = inactive_hex.trim().trim_start_matches('#');
        if active_rgb.len() != 6
            || inactive_rgb.len() != 6
            || !active_rgb.chars().all(|c| c.is_ascii_hexdigit())
            || !inactive_rgb.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(SensorError::InvalidRequest(
                "Invalid RGB hex color supplied to apply_live_aesthetics".to_string(),
            ));
        }

        let r = rounding.min(24);
        let gi = gaps_in.min(32);
        let go = gaps_out.min(48);
        let blur_val = if blur_enabled { "true" } else { "false" };

        let keywords = [
            format!("keyword general:col.active_border rgb({active_rgb})"),
            format!("keyword general:col.inactive_border rgb({inactive_rgb})"),
            format!("keyword decoration:rounding {r}"),
            format!("keyword general:gaps_in {gi}"),
            format!("keyword general:gaps_out {go}"),
            format!("keyword decoration:blur:enabled {blur_val}"),
        ];

        for kw in &keywords {
            Self::query_raw(kw).await?;
        }
        Ok(())
    }
}

/// Shell interpreters, privilege escalators, scripting runtimes, and destructive/exfiltration
/// utilities that must never be launched directly via `hyprland_dispatch exec` (use `holodeck_exec`).
const BLOCKED_EXEC_PROGRAMS: &[&str] = &[
    "sh",
    "bash",
    "dash",
    "zsh",
    "fish",
    "ksh",
    "csh",
    "tcsh",
    "ash",
    "busybox",
    "env",
    "sudo",
    "su",
    "pkexec",
    "doas",
    "chmod",
    "chown",
    "rm",
    "rmdir",
    "dd",
    "mkfs",
    "mount",
    "umount",
    "kill",
    "killall",
    "pkill",
    "systemctl",
    "reboot",
    "poweroff",
    "shutdown",
    "curl",
    "wget",
    "nc",
    "ncat",
    "netcat",
    "socat",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "python",
    "python3",
    "perl",
    "ruby",
    "node",
    "nodejs",
    "php",
    "lua",
    "awk",
    "sed",
    "xargs",
    "find",
];

fn is_valid_binary_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

fn is_immutable_nix_store_bin(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/nix/store/")?;
    if rest.contains("..") {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    // Require exact `/nix/store/<drv-dir>/bin/<binary>` shape
    if parts.len() != 3 || parts[1] != "bin" {
        return None;
    }
    let drv_dir = parts[0];
    let bin_name = parts[2];
    if drv_dir.len() < 34 || !is_valid_binary_name(bin_name) {
        return None;
    }
    if !drv_dir
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
    {
        return None;
    }
    Some(bin_name)
}

fn is_safe_desktop_arg(arg: &str) -> bool {
    if arg.is_empty() || arg.len() > 256 {
        return false;
    }
    if arg.starts_with("http://") || arg.starts_with("https://") {
        return true;
    }
    if let Some(file_path) = arg.strip_prefix("file://") {
        return isolinear_core::path::validate_workspace_path_str(file_path).is_ok();
    }
    if arg.starts_with('/') {
        return isolinear_core::path::validate_workspace_path_str(arg).is_ok();
    }
    if arg.starts_with('~') {
        return false;
    }
    // Plain flags or relative names without traversal
    !arg.contains("..")
}

/// Validates an `exec <cmd>` argument for `hyprland_dispatch`.
///
/// Permits launching installed desktop applications and immutable `/nix/store/.../bin/...`
/// executables (including with validated user file paths or URLs) while strictly blocking
/// shell metacharacters, raw shell interpreters, privilege escalation, and unvalidated host paths.
#[must_use]
pub fn is_allowed_hyprland_exec(cmd_arg: &str) -> bool {
    let trimmed = cmd_arg.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return false;
    }

    // Reject shell metacharacters, command substitution, quotes, redirections, and control chars
    if trimmed.chars().any(|c| {
        matches!(
            c,
            ';' | '&' | '|' | '`' | '$' | '(' | ')' | '<' | '>' | '\\' | '\'' | '"' | '\n' | '\r'
        ) || c.is_control()
    }) {
        return false;
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let Some(&program) = tokens.first() else {
        return false;
    };

    let program_leaf = if program.contains('/') {
        let Some(leaf) = is_immutable_nix_store_bin(program) else {
            return false;
        };
        leaf
    } else if is_valid_binary_name(program) {
        program
    } else {
        return false;
    };

    let leaf_lower = program_leaf.to_ascii_lowercase();
    if BLOCKED_EXEC_PROGRAMS.contains(&leaf_lower.as_str()) {
        return false;
    }

    let args = &tokens[1..];
    match leaf_lower.as_str() {
        "kitty" | "alacritty" | "foot" | "wezterm" => {
            if args.is_empty() {
                return true;
            }
            // Permit launching safe interactive TUI tools via `-e <tool>` (never shells or scripts)
            if args.len() == 2 && args[0] == "-e" {
                let tui = args[1];
                is_valid_binary_name(tui)
                    && !BLOCKED_EXEC_PROGRAMS.contains(&tui.to_ascii_lowercase().as_str())
            } else {
                false
            }
        }
        "xdg-open" => {
            args.len() == 1
                && (args[0].starts_with("http://")
                    || args[0].starts_with("https://")
                    || args[0]
                        .strip_prefix("file://")
                        .map_or(args[0], |p| p)
                        .starts_with('/')
                        && is_safe_desktop_arg(args[0]))
        }
        _ => args.iter().all(|a| is_safe_desktop_arg(a)),
    }
}

/// Safely escapes a string for inclusion in a Lua double-quoted string literal.
fn escape_lua_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len().saturating_add(8));
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            c if c.is_control() => {
                use std::fmt::Write;
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn nix_uid() -> u32 {
    // Current user UID fallback
    // In linux libc or rust standard library without unsafe:
    // read /proc/self/status or fallback to 1000
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:\t") {
                if let Some(uid_str) = rest.split_whitespace().next() {
                    if let Ok(uid) = uid_str.parse::<u32>() {
                        return uid;
                    }
                }
            }
        }
    }
    1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_escape_lua_string() {
        let input = r#"kitty"; os.execute("rm -rf /"); --"#;
        let escaped = escape_lua_string(input);
        assert_eq!(escaped, r#"kitty\"; os.execute(\"rm -rf /\"); --"#);

        let input_newlines = "hello\nworld\\test\"quote";
        let escaped_newlines = escape_lua_string(input_newlines);
        assert_eq!(escaped_newlines, "hello\\nworld\\\\test\\\"quote");

        let input_utf8 = "kitty 日本語 — test";
        let escaped_utf8 = escape_lua_string(input_utf8);
        assert_eq!(escaped_utf8, "kitty 日本語 — test");
    }
}
