//! Opt-in Wayland GUI input fallback with hardware kill-switch & credential blocking (v1.2.0).
//!
//! Native D-Bus, `PipeWire`, Hyprland IPC, and NixOS MCP tools are always preferred.
//! `input_act` provides a strictly audited, interruptible fallback (`ydotool` / `wtype`)
//! for interacting with legacy third-party GUI apps that expose no programmatic API.
//!
//! Safety invariants:
//! - Refuses all actions when the emergency kill-switch (`gui_abort.lock`) is engaged.
//! - Refuses all actions when `hyprlock` is active or a credential/Polkit window is focused.
//! - Rejects control-character injection and uses a strict allowlist for evdev key names.

use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use crate::vision::enforce_desktop_privacy_guard;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Maximum text length permitted in a single `input_act` `type` action.
pub const MAX_TYPE_CHARS: usize = 500;

/// Returns the runtime sentinel path for the emergency GUI automation kill-switch.
#[must_use]
pub fn abort_lock_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("isolinear").join("gui_abort.lock")
}

/// Returns `true` if the operator has engaged the GUI automation kill-switch.
#[must_use]
pub fn is_gui_aborted() -> bool {
    abort_lock_path().exists()
}

/// Engages the emergency GUI automation kill-switch immediately.
pub fn trigger_gui_abort(reason: &str) -> Result<PathBuf> {
    let path = abort_lock_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = json!({
        "aborted": true,
        "reason": reason,
        "timestamp": crate::timeline::now_epoch_secs(),
    });
    std::fs::write(&path, serde_json::to_vec_pretty(&payload)?)?;
    Ok(path)
}

/// Clears the emergency GUI automation kill-switch so subsequent operator-requested
/// GUI actions may resume.
pub fn clear_gui_abort() -> Result<bool> {
    let path = abort_lock_path();
    if path.exists() {
        std::fs::remove_file(&path)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Supported structured GUI fallback actions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InputAction {
    /// Move the Wayland pointer to `(x, y)` using closed-loop Hyprland `cursorpos` feedback.
    Move {
        /// Target X coordinate (`0..=16384`).
        x: i32,
        /// Target Y coordinate (`0..=16384`).
        y: i32,
    },
    /// Click a mouse button (optionally moving to `(x, y)` first).
    Click {
        /// Optional target X coordinate.
        #[serde(default)]
        x: Option<i32>,
        /// Optional target Y coordinate.
        #[serde(default)]
        y: Option<i32>,
        /// Button name: `"left"` (default), `"right"`, or `"middle"`.
        #[serde(default = "default_left_button")]
        button: String,
        /// If `true`, perform a double click.
        #[serde(default)]
        double: bool,
    },
    /// Type printable UTF-8 text into the currently focused Wayland surface.
    Type {
        /// Text string to type (max 500 characters; no raw control characters).
        text: String,
    },
    /// Press a single key or modifier chord (e.g. `"Return"`, `"Escape"`, `"Ctrl+c"`, `"Super+Space"`).
    Key {
        /// Key or chord expression.
        combo: String,
    },
    /// Scroll vertically by `delta_y` wheel clicks (clamped `-20..=20`).
    Scroll {
        /// Positive scrolls up, negative scrolls down.
        delta_y: i32,
    },
}

fn default_left_button() -> String {
    "left".to_string()
}

/// Maps an allowlisted human key name to its Linux `input-event-codes.h` keycode.
#[must_use]
pub fn resolve_linux_keycode(name: &str) -> Option<u16> {
    match name.trim().to_ascii_lowercase().as_str() {
        "esc" | "escape" => Some(1),
        "1" => Some(2),
        "2" => Some(3),
        "3" => Some(4),
        "4" => Some(5),
        "5" => Some(6),
        "6" => Some(7),
        "7" => Some(8),
        "8" => Some(9),
        "9" => Some(10),
        "0" => Some(11),
        "minus" | "-" => Some(12),
        "equal" | "=" => Some(13),
        "backspace" => Some(14),
        "tab" => Some(15),
        "q" => Some(16),
        "w" => Some(17),
        "e" => Some(18),
        "r" => Some(19),
        "t" => Some(20),
        "y" => Some(21),
        "u" => Some(22),
        "i" => Some(23),
        "o" => Some(24),
        "p" => Some(25),
        "return" | "enter" => Some(28),
        "ctrl" | "control" | "lctrl" => Some(29),
        "a" => Some(30),
        "s" => Some(31),
        "d" => Some(32),
        "f" => Some(33),
        "g" => Some(34),
        "h" => Some(35),
        "j" => Some(36),
        "k" => Some(37),
        "l" => Some(38),
        "shift" | "lshift" => Some(42),
        "z" => Some(44),
        "x" => Some(45),
        "c" => Some(46),
        "v" => Some(47),
        "b" => Some(48),
        "n" => Some(49),
        "m" => Some(50),
        "slash" | "/" => Some(53),
        "alt" | "lalt" => Some(56),
        "space" => Some(57),
        "f1" => Some(59),
        "f2" => Some(60),
        "f3" => Some(61),
        "f4" => Some(62),
        "f5" => Some(63),
        "f6" => Some(64),
        "f7" => Some(65),
        "f8" => Some(66),
        "f9" => Some(67),
        "f10" => Some(68),
        "f11" => Some(87),
        "f12" => Some(88),
        "home" => Some(102),
        "up" => Some(103),
        "pageup" | "pgup" => Some(104),
        "left" => Some(105),
        "right" => Some(106),
        "end" => Some(107),
        "down" => Some(108),
        "pagedown" | "pgdn" => Some(109),
        "delete" | "del" => Some(111),
        "super" | "meta" | "logo" | "lmeta" => Some(125),
        _ => None,
    }
}

/// Converts a key chord string (e.g. `"Super+Space"`, `"Ctrl+Shift+t"`) into the
/// ordered `ydotool key` `<code>:1` press and `<code>:0` release arguments.
pub fn build_ydotool_key_sequence(combo: &str) -> Result<Vec<String>> {
    let trimmed = combo.trim();
    if trimmed.is_empty() {
        return Err(SensorError::InvalidRequest(
            "Key combo cannot be empty".to_string(),
        ));
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if parts.len() > 4 {
        return Err(SensorError::InvalidRequest(format!(
            "Key combo '{combo}' exceeds maximum chord depth of 4 keys"
        )));
    }
    let mut codes = Vec::with_capacity(parts.len());
    for part in parts {
        let code = resolve_linux_keycode(part).ok_or_else(|| {
            SensorError::InvalidRequest(format!("Unsupported key name '{part}' in combo '{combo}'"))
        })?;
        codes.push(code);
    }

    let mut seq = Vec::with_capacity(codes.len() * 2);
    for &code in &codes {
        seq.push(format!("{code}:1"));
    }
    for &code in codes.iter().rev() {
        seq.push(format!("{code}:0"));
    }
    Ok(seq)
}

/// Validates printable text before typing via `ydotool`/`wtype`.
pub fn validate_type_text(text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(SensorError::InvalidRequest(
            "Text to type cannot be empty".to_string(),
        ));
    }
    if text.chars().count() > MAX_TYPE_CHARS {
        return Err(SensorError::InvalidRequest(format!(
            "Text length exceeds maximum of {MAX_TYPE_CHARS} characters"
        )));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(SensorError::InvalidRequest(
            "Text contains disallowed ASCII/Unicode control characters".to_string(),
        ));
    }
    Ok(())
}

fn validate_coords(x: i32, y: i32) -> Result<()> {
    if !(0..=16_384).contains(&x) || !(0..=16_384).contains(&y) {
        return Err(SensorError::InvalidRequest(format!(
            "Pointer coordinates ({x}, {y}) out of valid range 0..=16384"
        )));
    }
    Ok(())
}

async fn query_cursor_pos() -> Option<(i32, i32)> {
    let raw = HyprlandClient::query_raw("j/cursorpos").await.ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let x = i32::try_from(val.get("x")?.as_i64()?).ok()?;
    let y = i32::try_from(val.get("y")?.as_i64()?).ok()?;
    Some((x, y))
}

async fn move_pointer_closed_loop(tx: i32, ty: i32) -> Result<(i32, i32)> {
    validate_coords(tx, ty)?;
    for _ in 0..8 {
        if is_gui_aborted() {
            return Err(SensorError::InvalidRequest(
                "GUI automation halted mid-motion by operator kill-switch".to_string(),
            ));
        }
        let Some((cx, cy)) = query_cursor_pos().await else {
            // Fallback to absolute ydotool move if Hyprland cursorpos is unavailable
            let out = tokio::process::Command::new("ydotool")
                .args([
                    "mousemove",
                    "--absolute",
                    "-x",
                    &tx.to_string(),
                    "-y",
                    &ty.to_string(),
                ])
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!("Failed to execute ydotool: {e}"))
                })?;
            if !out.status.success() {
                return Err(SensorError::ServiceUnavailable(format!(
                    "ydotool mousemove failed with status {}",
                    out.status
                )));
            }
            return Ok((tx, ty));
        };

        let rx = tx - cx;
        let ry = ty - cy;
        if (-3..=3).contains(&rx) && (-3..=3).contains(&ry) {
            return Ok((cx, cy));
        }

        let dx = if rx.abs() <= 1 { rx } else { rx / 2 };
        let dy = if ry.abs() <= 1 { ry } else { ry / 2 };
        let out = tokio::process::Command::new("ydotool")
            .args(["mousemove", "-x", &dx.to_string(), "-y", &dy.to_string()])
            .output()
            .await
            .map_err(|e| {
                SensorError::ServiceUnavailable(format!("Failed to execute ydotool: {e}"))
            })?;
        if !out.status.success() {
            return Err(SensorError::ServiceUnavailable(format!(
                "ydotool mousemove failed with status {}",
                out.status
            )));
        }
        tokio::time::sleep(std::time::Duration::from_millis(35)).await;
    }
    Ok(query_cursor_pos().await.unwrap_or((tx, ty)))
}

/// Executes a single audited GUI fallback action after verifying the kill-switch
/// and lockscreen/credential privacy guardrails.
#[allow(clippy::too_many_lines)]
pub async fn execute_input_action(action: &InputAction) -> Result<Value> {
    if is_gui_aborted() {
        return Err(SensorError::InvalidRequest(
            "GUI automation is paused by operator kill-switch (gui_abort.lock). Call input_resume or clear the abort lock to continue.".to_string(),
        ));
    }

    let active_window = enforce_desktop_privacy_guard("input_act").await?;

    match action {
        InputAction::Move { x, y } => {
            let (fx, fy) = move_pointer_closed_loop(*x, *y).await?;
            Ok(json!({
                "executed": true,
                "action": "move",
                "target": { "x": x, "y": y },
                "landed": { "x": fx, "y": fy },
                "active_window": active_window,
            }))
        }
        InputAction::Click {
            x,
            y,
            button,
            double,
        } => {
            let btn_hex = match button.trim().to_ascii_lowercase().as_str() {
                "left" => "0xC0",
                "right" => "0xC1",
                "middle" => "0xC2",
                other => {
                    return Err(SensorError::InvalidRequest(format!(
                        "Unsupported mouse button '{other}' (expected left, right, or middle)"
                    )));
                }
            };
            let landed = if let (Some(tx), Some(ty)) = (x, y) {
                Some(move_pointer_closed_loop(*tx, *ty).await?)
            } else {
                query_cursor_pos().await
            };
            let clicks = if *double { 2 } else { 1 };
            for i in 0..clicks {
                let out = tokio::process::Command::new("ydotool")
                    .args(["click", btn_hex])
                    .output()
                    .await
                    .map_err(|e| {
                        SensorError::ServiceUnavailable(format!("Failed to execute ydotool: {e}"))
                    })?;
                if !out.status.success() {
                    return Err(SensorError::ServiceUnavailable(format!(
                        "ydotool click failed with status {}",
                        out.status
                    )));
                }
                if i + 1 < clicks {
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                }
            }
            Ok(json!({
                "executed": true,
                "action": "click",
                "button": button,
                "double": double,
                "landed": landed.map(|(lx, ly)| json!({"x": lx, "y": ly})),
                "active_window": active_window,
            }))
        }
        InputAction::Type { text } => {
            validate_type_text(text)?;
            let out = tokio::process::Command::new("ydotool")
                .args(["type", "--key-delay", "10", "--", text])
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!("Failed to execute ydotool type: {e}"))
                })?;
            if !out.status.success() {
                return Err(SensorError::ServiceUnavailable(format!(
                    "ydotool type failed with status {}",
                    out.status
                )));
            }
            Ok(json!({
                "executed": true,
                "action": "type",
                "chars": text.chars().count(),
                "active_window": active_window,
            }))
        }
        InputAction::Key { combo } => {
            let seq = build_ydotool_key_sequence(combo)?;
            let out = tokio::process::Command::new("ydotool")
                .arg("key")
                .args(&seq)
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!("Failed to execute ydotool key: {e}"))
                })?;
            if !out.status.success() {
                return Err(SensorError::ServiceUnavailable(format!(
                    "ydotool key failed with status {}",
                    out.status
                )));
            }
            Ok(json!({
                "executed": true,
                "action": "key",
                "combo": combo,
                "active_window": active_window,
            }))
        }
        InputAction::Scroll { delta_y } => {
            let clamped = (*delta_y).clamp(-20, 20);
            let out = tokio::process::Command::new("ydotool")
                .args(["mousemove", "-w", "-x", "0", "-y", &clamped.to_string()])
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!(
                        "Failed to execute ydotool scroll: {e}"
                    ))
                })?;
            if !out.status.success() {
                return Err(SensorError::ServiceUnavailable(format!(
                    "ydotool scroll failed with status {}",
                    out.status
                )));
            }
            Ok(json!({
                "executed": true,
                "action": "scroll",
                "delta_y": clamped,
                "active_window": active_window,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_combo_sequence_builder() {
        let seq = build_ydotool_key_sequence("Super+Space").unwrap_or_default();
        assert_eq!(seq, vec!["125:1", "57:1", "57:0", "125:0"]);

        let esc = build_ydotool_key_sequence("Escape").unwrap_or_default();
        assert_eq!(esc, vec!["1:1", "1:0"]);

        assert!(build_ydotool_key_sequence("UnknownKey").is_err());
        assert!(build_ydotool_key_sequence("").is_err());
        assert!(build_ydotool_key_sequence("Ctrl+Alt+Shift+Super+a").is_err());
    }

    #[test]
    fn test_validate_type_text_rejects_control_chars_and_oversize() {
        assert!(validate_type_text("Hello ISOLinear!").is_ok());
        assert!(validate_type_text("").is_err());
        assert!(validate_type_text("bad\x07bell").is_err());
        assert!(validate_type_text(&"a".repeat(MAX_TYPE_CHARS + 1)).is_err());
    }

    #[test]
    fn test_abort_kill_switch_lifecycle() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let _ = clear_gui_abort();
        assert!(!is_gui_aborted());
        let path = trigger_gui_abort("unit test")?;
        assert!(path.exists());
        assert!(is_gui_aborted());
        let cleared = clear_gui_abort()?;
        assert!(cleared);
        assert!(!is_gui_aborted());
        Ok(())
    }
}
