//! Privacy-gated Wayland screen vision capture for `sensor-array` (v1.2.0).
//!
//! Captures the active Wayland output, a rectangular region, or the currently
//! focused Hyprland window via `grim` into RAM-backed `$XDG_RUNTIME_DIR`,
//! parses PNG dimensions in pure Rust, and enforces strict credential/lockscreen
//! privacy guardrails before returning image payloads to multimodal LLMs.

use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum captured PNG file size accepted on disk (8 MiB).
pub const MAX_CAPTURE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum raw PNG size eligible for inline base64 encoding in MCP responses (4 MiB).
pub const MAX_INLINE_BASE64_BYTES: usize = 4 * 1024 * 1024;
/// Maximum retained ephemeral capture files in `$XDG_RUNTIME_DIR/isolinear/vision`.
const MAX_RETAINED_CAPTURES: usize = 4;

static CAPTURE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Rectangular screen region in logical Wayland pixels (`x,y WxH`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct CaptureRegion {
    /// Left X coordinate in pixels.
    pub x: i32,
    /// Top Y coordinate in pixels.
    pub y: i32,
    /// Width in pixels (`1..=16384`).
    pub width: u32,
    /// Height in pixels (`1..=16384`).
    pub height: u32,
}

impl CaptureRegion {
    /// Validates bounds and formats a `grim -g` geometry string (`"x,y WxH"`).
    pub fn to_grim_geometry(self) -> Result<String> {
        if self.width == 0 || self.height == 0 || self.width > 16_384 || self.height > 16_384 {
            return Err(SensorError::InvalidRequest(format!(
                "Invalid capture region dimensions: {}x{} (must be 1..=16384)",
                self.width, self.height
            )));
        }
        if !(-16_384..=16_384).contains(&self.x) || !(-16_384..=16_384).contains(&self.y) {
            return Err(SensorError::InvalidRequest(format!(
                "Invalid capture region origin: ({}, {})",
                self.x, self.y
            )));
        }
        Ok(format!(
            "{},{} {}x{}",
            self.x, self.y, self.width, self.height
        ))
    }
}

/// Active Hyprland window metadata inspected for privacy guardrails and window-scoped capture.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActiveWindowInfo {
    /// Hyprland window class (e.g. `"firefox"`, `"kitty"`).
    pub class: String,
    /// Hyprland window title.
    pub title: String,
    /// Hyprland window address.
    pub address: String,
    /// Window X coordinate.
    pub x: i32,
    /// Window Y coordinate.
    pub y: i32,
    /// Window width in pixels.
    pub width: u32,
    /// Window height in pixels.
    pub height: u32,
}

/// Request parameters for `screen_capture`.
#[derive(Debug, Clone, Default)]
pub struct ScreenCaptureRequest {
    /// Optional explicit capture region.
    pub region: Option<CaptureRegion>,
    /// If `true`, crop to the currently focused Hyprland window.
    pub active_window_only: bool,
    /// Whether to include an inline RFC 4648 base64 PNG string for multimodal LLMs.
    pub include_base64: bool,
}

/// Structured result returned by `screen_capture`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenCaptureResult {
    /// Path to the ephemeral PNG in `$XDG_RUNTIME_DIR/isolinear/vision/`.
    pub path: String,
    /// Image width parsed from the PNG `IHDR` header.
    pub width: u32,
    /// Image height parsed from the PNG `IHDR` header.
    pub height: u32,
    /// Raw PNG byte length.
    pub bytes: usize,
    /// Active window at the moment of capture, if Hyprland reported one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_window: Option<ActiveWindowInfo>,
    /// Base64-encoded PNG image data when `include_base64` is true and size permits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_base64: Option<String>,
    /// MIME type (`"image/png"`).
    pub mime_type: String,
}

/// Sensitive window class substrings blocked from screen vision & GUI automation.
const SENSITIVE_CLASS_PATTERNS: &[&str] = &[
    "hyprpolkitagent",
    "polkit",
    "pinentry",
    "keepass",
    "1password",
    "bitwarden",
    "seahorse",
    "gnome-keyring",
    "gcr-prompter",
    "kwallet",
    "enpass",
    "proton-pass",
];

/// Sensitive window title substrings blocked from screen vision & GUI automation.
const SENSITIVE_TITLE_PATTERNS: &[&str] = &[
    "password manager",
    "unlock keyring",
    "authentication required",
    "private browsing",
    "incognito",
    "inprivate",
    "pinentry",
    "gpg passphrase",
];

/// Checks whether a window class/title matches a protected credential, auth, or private surface.
#[must_use]
pub fn is_sensitive_window(class: &str, title: &str) -> Option<&'static str> {
    let class_lc = class.to_ascii_lowercase();
    for pat in SENSITIVE_CLASS_PATTERNS {
        if class_lc.contains(pat) {
            return Some(pat);
        }
    }
    let title_lc = title.to_ascii_lowercase();
    SENSITIVE_TITLE_PATTERNS
        .iter()
        .copied()
        .find(|pat| title_lc.contains(pat))
}

/// Checks safely via `/proc/*/comm` whether a Wayland screen locker (`hyprlock`/`swaylock`) is running.
#[must_use]
pub fn is_lockscreen_active() -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) {
            let trimmed = comm.trim();
            if matches!(trimmed, "hyprlock" | "swaylock" | "gtklock") {
                return true;
            }
        }
    }
    false
}

/// Queries Hyprland's IPC socket for the currently focused window metadata.
pub async fn query_active_window() -> Option<ActiveWindowInfo> {
    let raw = HyprlandClient::query_raw("j/activewindow").await.ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let address = val.get("address")?.as_str()?.to_string();
    if address.is_empty() {
        return None;
    }
    let class = val
        .get("class")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let title = val
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let at = val.get("at").and_then(Value::as_array);
    let size = val.get("size").and_then(Value::as_array);
    let x = at
        .and_then(|a| a.first())
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0);
    let y = at
        .and_then(|a| a.get(1))
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0);
    let width = size
        .and_then(|s| s.first())
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let height = size
        .and_then(|s| s.get(1))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    Some(ActiveWindowInfo {
        class,
        title,
        address,
        x,
        y,
        width,
        height,
    })
}

/// Enforces lockscreen and sensitive-window privacy guardrails before vision or GUI actions.
pub async fn enforce_desktop_privacy_guard(operation: &str) -> Result<Option<ActiveWindowInfo>> {
    if is_lockscreen_active() {
        return Err(SensorError::InvalidRequest(format!(
            "Privacy guardrail blocked {operation}: screen locker (hyprlock) is active"
        )));
    }
    let active = query_active_window().await;
    if let Some(ref win) = active {
        if let Some(matched) = is_sensitive_window(&win.class, &win.title) {
            return Err(SensorError::InvalidRequest(format!(
                "Privacy guardrail blocked {operation}: active window '{}' ({}) matches protected credential surface '{matched}'",
                win.title, win.class
            )));
        }
    }
    Ok(active)
}

/// Parses `(width, height)` from a PNG file's `IHDR` header in pure Rust.
#[must_use]
pub fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

/// Pure-Rust RFC 4648 standard Base64 encoder (zero extra dependencies).
#[must_use]
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn vision_runtime_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("isolinear").join("vision")
}

fn prune_old_captures(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("capture_")
                && Path::new(&name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                Some((name, e.path()))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_path) in files.into_iter().skip(MAX_RETAINED_CAPTURES) {
        let _ = std::fs::remove_file(old_path);
    }
}

/// Captures the live Wayland screen (or active window / region) using `grim`
/// after enforcing lockscreen and sensitive-window privacy guardrails.
pub async fn capture_screen(req: &ScreenCaptureRequest) -> Result<ScreenCaptureResult> {
    let active_window = enforce_desktop_privacy_guard("screen_capture").await?;

    let effective_region = req.region.or_else(|| {
        if req.active_window_only {
            active_window.as_ref().and_then(|w| {
                (w.width > 0 && w.height > 0).then_some(CaptureRegion {
                    x: w.x,
                    y: w.y,
                    width: w.width,
                    height: w.height,
                })
            })
        } else {
            None
        }
    });

    let dir = vision_runtime_dir();
    std::fs::create_dir_all(&dir)?;

    let seq = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = crate::timeline::now_epoch_secs();
    let out_path = dir.join(format!("capture_{ts}_{seq:04}.png"));

    let mut cmd = tokio::process::Command::new("grim");
    if let Some(region) = effective_region {
        let geom = region.to_grim_geometry()?;
        cmd.args(["-g", &geom]);
    }
    cmd.arg(&out_path);

    let output = cmd.output().await.map_err(|e| {
        SensorError::ServiceUnavailable(format!(
            "Failed to execute 'grim' for Wayland screen capture: {e}"
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_file(&out_path);
        return Err(SensorError::ServiceUnavailable(format!(
            "Wayland screen capture via grim failed ({}): {}",
            output.status,
            stderr.trim()
        )));
    }

    let bytes = std::fs::read(&out_path)?;
    if bytes.len() > MAX_CAPTURE_BYTES {
        let _ = std::fs::remove_file(&out_path);
        return Err(SensorError::InvalidRequest(format!(
            "Captured PNG exceeds maximum allowed size ({} > {MAX_CAPTURE_BYTES} bytes)",
            bytes.len()
        )));
    }

    let (width, height) = parse_png_dimensions(&bytes).unwrap_or((0, 0));
    let image_base64 = if req.include_base64 && bytes.len() <= MAX_INLINE_BASE64_BYTES {
        Some(encode_base64(&bytes))
    } else {
        None
    };

    prune_old_captures(&dir);

    Ok(ScreenCaptureResult {
        path: out_path.to_string_lossy().to_string(),
        width,
        height,
        bytes: bytes.len(),
        active_window,
        image_base64,
        mime_type: "image/png".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sensitive_window_guardrail_blocks_credentials() {
        assert_eq!(
            is_sensitive_window("org.keepassxc.KeePassXC", "Vault.kdbx"),
            Some("keepass")
        );
        assert_eq!(
            is_sensitive_window("hyprpolkitagent", "Authentication Required"),
            Some("hyprpolkitagent")
        );
        assert_eq!(
            is_sensitive_window("firefox", "Bank Login — Private Browsing"),
            Some("private browsing")
        );
        assert_eq!(
            is_sensitive_window("pinentry-qt", "Enter GPG Passphrase"),
            Some("pinentry")
        );
        assert_eq!(is_sensitive_window("kitty", "iso@workstation: ~"), None);
        assert_eq!(
            is_sensitive_window("firefox", "ISOLinear Docs — Mozilla Firefox"),
            None
        );
    }

    #[test]
    fn test_png_ihdr_dimension_parser() {
        let mut fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        fake_png.extend_from_slice(&13u32.to_be_bytes());
        fake_png.extend_from_slice(b"IHDR");
        fake_png.extend_from_slice(&1920u32.to_be_bytes());
        fake_png.extend_from_slice(&1080u32.to_be_bytes());
        assert_eq!(parse_png_dimensions(&fake_png), Some((1920, 1080)));
        assert_eq!(parse_png_dimensions(b"not-a-png"), None);
    }

    #[test]
    fn test_pure_rust_base64_encoder() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"ISOLinear"), "SVNPTGluZWFy");
    }

    #[test]
    fn test_capture_region_validation() {
        let valid = CaptureRegion {
            x: 100,
            y: 200,
            width: 800,
            height: 600,
        };
        assert_eq!(
            valid.to_grim_geometry().unwrap_or_default(),
            "100,200 800x600"
        );
        let invalid = CaptureRegion {
            x: 0,
            y: 0,
            width: 0,
            height: 100,
        };
        assert!(invalid.to_grim_geometry().is_err());
    }
}
