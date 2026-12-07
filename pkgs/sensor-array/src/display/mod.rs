//! Display backlight brightness telemetry and control.
//!
//! Reads Linux backlight brightness natively from `/sys/class/backlight` (pure safe Rust,
//! zero subprocesses) and adjusts brightness via `org.freedesktop.login1.Session.SetBrightness`
//! over D-Bus with a defensive `brightnessctl` CLI fallback.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zbus::Connection;

/// Information about a single hardware display backlight device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BacklightDevice {
    /// Kernel sysfs device name (e.g. `"intel_backlight"`, `"amdgpu_bl0"`).
    pub device: String,
    /// Current raw brightness value.
    pub brightness: u32,
    /// Maximum raw brightness value.
    pub max_brightness: u32,
    /// Normalized brightness percentage (`0.0` to `100.0`).
    pub percentage: f64,
}

/// Summary of display backlight brightness across all detected devices.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayBrightnessStatus {
    /// Whether any controllable backlight device was detected on this host.
    pub available: bool,
    /// Detected backlight devices sorted deterministically by name.
    pub devices: Vec<BacklightDevice>,
    /// Percentage of the primary backlight device, if available.
    pub primary_percentage: Option<f64>,
}

/// Client for inspecting and adjusting display backlight brightness.
#[derive(Debug, Clone)]
pub struct DisplayClient {
    system_conn: Option<Connection>,
}

impl DisplayClient {
    /// Creates a new `DisplayClient` backed by an optional system D-Bus connection.
    #[must_use]
    pub const fn new(system_conn: Option<Connection>) -> Self {
        Self { system_conn }
    }

    /// Queries the current brightness of all backlight devices.
    pub async fn get_brightness(&self) -> Result<DisplayBrightnessStatus> {
        let mut devices = read_backlights_from_dir(Path::new("/sys/class/backlight"));

        if devices.is_empty() {
            if let Some(cli_devices) = query_brightnessctl_devices().await {
                devices = cli_devices;
            }
        }

        let primary_percentage = devices.first().map(|d| d.percentage);
        Ok(DisplayBrightnessStatus {
            available: !devices.is_empty(),
            devices,
            primary_percentage,
        })
    }

    /// Sets display brightness to an absolute `percentage` (`0.0..=100.0`) or relative `delta`
    /// (`-100.0..=100.0`), optionally targeting a specific backlight `device`.
    pub async fn set_brightness(
        &self,
        percentage: Option<f64>,
        delta: Option<f64>,
        device: Option<&str>,
    ) -> Result<DisplayBrightnessStatus> {
        if percentage.is_none() && delta.is_none() {
            return Err(SensorError::InvalidRequest(
                "Either 'percentage' (0..100) or 'delta' (-100..100) must be provided".to_string(),
            ));
        }

        if let Some(dev_name) = device {
            validate_backlight_device_name(dev_name)?;
        }

        let current = self.get_brightness().await?;
        let target_dev = if let Some(req_name) = device {
            current
                .devices
                .iter()
                .find(|d| d.device == req_name)
                .cloned()
        } else {
            current.devices.first().cloned()
        };

        let Some(dev) = target_dev else {
            return Err(SensorError::ServiceUnavailable(
                "No controllable hardware backlight device found on this display (e.g. desktop monitor or VM)"
                    .to_string(),
            ));
        };

        let target_pct = compute_target_percentage(dev.percentage, percentage, delta)?;
        let raw_target = percentage_to_raw(target_pct, dev.max_brightness);

        // 1. Try native systemd-logind D-Bus SetBrightness (works rootless for active graphical session)
        let mut applied = false;
        if let Some(ref conn) = self.system_conn {
            let reply = conn
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1/session/auto",
                    Some("org.freedesktop.login1.Session"),
                    "SetBrightness",
                    &("backlight", dev.device.as_str(), raw_target),
                )
                .await;
            if reply.is_ok() {
                applied = true;
            }
        }

        // 2. Fallback to `brightnessctl` CLI if logind session D-Bus did not accept the request
        if !applied {
            apply_via_brightnessctl(&dev.device, target_pct).await?;
        }

        self.get_brightness().await
    }
}

/// Validates that a sysfs backlight device name is safe (alphanumeric, `.`, `_`, `-`).
pub fn validate_backlight_device_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return Err(SensorError::InvalidRequest(format!(
            "Invalid backlight device name '{name}'"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(SensorError::InvalidRequest(format!(
            "Backlight device name '{name}' contains forbidden characters"
        )));
    }
    Ok(())
}

/// Computes the clamped target brightness percentage from current state and optional target/delta.
pub fn compute_target_percentage(
    current_pct: f64,
    percentage: Option<f64>,
    delta: Option<f64>,
) -> Result<f64> {
    let raw = if let Some(pct) = percentage {
        if !pct.is_finite() {
            return Err(SensorError::InvalidRequest(
                "Brightness 'percentage' must be a finite number".to_string(),
            ));
        }
        pct
    } else if let Some(d) = delta {
        if !d.is_finite() {
            return Err(SensorError::InvalidRequest(
                "Brightness 'delta' must be a finite number".to_string(),
            ));
        }
        current_pct + d
    } else {
        return Err(SensorError::InvalidRequest(
            "Either 'percentage' or 'delta' is required".to_string(),
        ));
    };

    Ok(raw.clamp(0.0, 100.0))
}

/// Converts a percentage (`0.0..=100.0`) into a raw integer brightness value bounded by `max_brightness`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn percentage_to_raw(percentage: f64, max_brightness: u32) -> u32 {
    let clamped = percentage.clamp(0.0, 100.0);
    let scaled = (clamped / 100.0) * f64::from(max_brightness);
    let rounded = scaled.round();
    if rounded <= 0.0 {
        0
    } else if rounded >= f64::from(max_brightness) {
        max_brightness
    } else {
        rounded as u32
    }
}

/// Reads all backlight devices from a Linux sysfs directory (e.g. `/sys/class/backlight`).
#[must_use]
pub fn read_backlights_from_dir(backlight_root: &Path) -> Vec<BacklightDevice> {
    let Ok(entries) = std::fs::read_dir(backlight_root) else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let cur_str = std::fs::read_to_string(path.join("brightness"));
        let max_str = std::fs::read_to_string(path.join("max_brightness"));

        if let (Ok(c_raw), Ok(m_raw)) = (cur_str, max_str) {
            if let (Ok(brightness), Ok(max_brightness)) =
                (c_raw.trim().parse::<u32>(), m_raw.trim().parse::<u32>())
            {
                if max_brightness > 0 {
                    let percentage =
                        ((f64::from(brightness) / f64::from(max_brightness)) * 100.0 * 10.0)
                            .round()
                            / 10.0;
                    devices.push(BacklightDevice {
                        device: name,
                        brightness,
                        max_brightness,
                        percentage: percentage.clamp(0.0, 100.0),
                    });
                }
            }
        }
    }

    devices.sort_by(|a, b| a.device.cmp(&b.device));
    devices
}

/// Parses a single machine-readable output line from `brightnessctl -m`.
/// Format: `<device>,<class>,<current>,<percent%>,<max>`
#[must_use]
pub fn parse_brightnessctl_machine_line(line: &str) -> Option<BacklightDevice> {
    let parts: Vec<&str> = line.trim().split(',').collect();
    if parts.len() < 5 || parts[1] != "backlight" {
        return None;
    }
    let device = parts[0].trim().to_string();
    let brightness = parts[2].trim().parse::<u32>().ok()?;
    let max_brightness = parts[4].trim().parse::<u32>().ok()?;
    if max_brightness == 0 {
        return None;
    }
    let pct_field = parts[3].trim().trim_end_matches('%');
    let percentage = pct_field
        .parse::<f64>()
        .unwrap_or_else(|_| (f64::from(brightness) / f64::from(max_brightness)) * 100.0);
    Some(BacklightDevice {
        device,
        brightness,
        max_brightness,
        percentage: percentage.clamp(0.0, 100.0),
    })
}

fn find_brightnessctl_bin() -> Option<PathBuf> {
    if let Ok(override_bin) = std::env::var("BRIGHTNESSCTL_BIN") {
        let trimmed = override_bin.trim();
        if trimmed.is_empty() || trimmed == "disabled" || trimmed == "none" {
            return None;
        }
        let p = PathBuf::from(trimmed);
        return p.is_file().then_some(p);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("brightnessctl");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for standard in [
        "/run/current-system/sw/bin/brightnessctl",
        "/usr/bin/brightnessctl",
    ] {
        let p = PathBuf::from(standard);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

async fn query_brightnessctl_devices() -> Option<Vec<BacklightDevice>> {
    let bin = find_brightnessctl_bin()?;
    let out = tokio::process::Command::new(bin)
        .args(["-m", "-l", "-c", "backlight"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let devices: Vec<BacklightDevice> = stdout
        .lines()
        .filter_map(parse_brightnessctl_machine_line)
        .collect();
    if devices.is_empty() {
        None
    } else {
        Some(devices)
    }
}

async fn apply_via_brightnessctl(device: &str, target_pct: f64) -> Result<()> {
    let bin = find_brightnessctl_bin().ok_or_else(|| {
        SensorError::ServiceUnavailable(
            "Unable to set brightness via logind D-Bus and 'brightnessctl' binary was not found"
                .to_string(),
        )
    })?;

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pct_int = target_pct.round().clamp(0.0, 100.0) as u32;
    let pct_arg = format!("{pct_int}%");

    let out = tokio::process::Command::new(bin)
        .args(["-d", device, "set", &pct_arg])
        .output()
        .await
        .map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to run brightnessctl: {e}"))
        })?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(SensorError::ServiceUnavailable(format!(
            "brightnessctl failed: {}",
            err.trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_backlights_from_sysfs_dir() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempfile::tempdir()?;
        let dev_dir = tmp.path().join("intel_backlight");
        std::fs::create_dir_all(&dev_dir)?;
        std::fs::write(dev_dir.join("brightness"), "375\n")?;
        std::fs::write(dev_dir.join("max_brightness"), "1000\n")?;

        let devices = read_backlights_from_dir(tmp.path());
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].device, "intel_backlight");
        assert_eq!(devices[0].brightness, 375);
        assert_eq!(devices[0].max_brightness, 1000);
        assert!((devices[0].percentage - 37.5).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn test_parse_brightnessctl_machine_line() {
        let parsed = parse_brightnessctl_machine_line("amdgpu_bl0,backlight,128,50%,255");
        assert!(parsed.is_some());
        if let Some(dev) = parsed {
            assert_eq!(dev.device, "amdgpu_bl0");
            assert_eq!(dev.brightness, 128);
            assert_eq!(dev.max_brightness, 255);
            assert!((dev.percentage - 50.0).abs() < 0.01);
        }
        assert!(parse_brightnessctl_machine_line("tpacpi::kbd_backlight,leds,1,50%,2").is_none());
    }

    #[test]
    fn test_compute_target_percentage_and_validation() {
        assert_eq!(
            compute_target_percentage(60.0, None, Some(-25.0)).ok(),
            Some(35.0)
        );
        assert_eq!(
            compute_target_percentage(90.0, None, Some(30.0)).ok(),
            Some(100.0)
        );
        assert_eq!(
            compute_target_percentage(10.0, None, Some(-50.0)).ok(),
            Some(0.0)
        );
        assert!(compute_target_percentage(50.0, Some(f64::NAN), None).is_err());
        assert_eq!(percentage_to_raw(50.0, 1000), 500);
        assert!(validate_backlight_device_name("intel_backlight").is_ok());
        assert!(validate_backlight_device_name("../etc").is_err());
        assert!(validate_backlight_device_name("-flag").is_err());
    }
}
