//! Pure-Rust system health telemetry (`/proc`, `/sys/class/hwmon`, `/sys/class/thermal`)
//! and `systemd-logind` session power/lock control (`org.freedesktop.login1`).

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use zbus::Connection;

/// Linux 1, 5, and 15-minute load averages.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LoadAverage {
    /// 1-minute load average.
    pub one_min: f64,
    /// 5-minute load average.
    pub five_min: f64,
    /// 15-minute load average.
    pub fifteen_min: f64,
}

/// System RAM and swap utilization summary in MiB.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemoryInfo {
    /// Total physical memory in MiB.
    pub total_mb: u64,
    /// Available memory in MiB.
    pub available_mb: u64,
    /// Used physical memory (`total - available`) in MiB.
    pub used_mb: u64,
    /// Percentage of physical memory used (`0.0..=100.0`).
    pub used_percent: f64,
    /// Total swap space in MiB.
    pub swap_total_mb: u64,
    /// Used swap space in MiB.
    pub swap_used_mb: u64,
}

/// A single kernel thermal sensor reading in degrees Celsius.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThermalReading {
    /// Human-readable sensor label (e.g. `"coretemp/Package id 0"` or `"x86_pkg_temp"`).
    pub label: String,
    /// Kernel subsystem source (`"hwmon"` or `"thermal_zone"`).
    pub source: String,
    /// Measured temperature in degrees Celsius.
    pub temp_celsius: f64,
}

/// Aggregated workstation health snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemHealth {
    /// System uptime in whole seconds, if readable.
    pub uptime_secs: Option<u64>,
    /// CPU load averages, if readable.
    pub load_average: Option<LoadAverage>,
    /// Memory and swap statistics, if readable.
    pub memory: Option<MemoryInfo>,
    /// Detected kernel thermal sensor readings sorted by label.
    pub thermals: Vec<ThermalReading>,
}

/// Client for pure-Rust system health introspection and `org.freedesktop.login1` session control.
#[derive(Debug, Clone)]
pub struct SystemClient {
    system_conn: Option<Connection>,
}

impl SystemClient {
    /// Constructs a new `SystemClient` with an optional system D-Bus connection.
    #[must_use]
    pub const fn new(system_conn: Option<Connection>) -> Self {
        Self { system_conn }
    }

    /// Collects live CPU load, memory/swap, uptime, and hardware thermal telemetry.
    #[must_use]
    pub fn get_health(&self) -> SystemHealth {
        let uptime_secs = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| parse_uptime(&s));
        let load_average = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| parse_loadavg(&s));
        let memory = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| parse_meminfo(&s));
        let thermals = read_thermals_from(
            Path::new("/sys/class/thermal"),
            Path::new("/sys/class/hwmon"),
        );

        SystemHealth {
            uptime_secs,
            load_average,
            memory,
            thermals,
        }
    }

    /// Executes a session or power control action (`lock`, `suspend`, `reboot`, `poweroff`).
    ///
    /// Disruptive actions (`suspend`, `reboot`, `poweroff`) require `confirm: true`.
    pub async fn session_control(&self, action: &str, confirm: bool) -> Result<Value> {
        match action {
            "lock" => {
                // 1. Prefer native org.freedesktop.login1 LockSession on active session
                if let Some(ref conn) = self.system_conn {
                    if conn
                        .call_method(
                            Some("org.freedesktop.login1"),
                            "/org/freedesktop/login1/session/auto",
                            Some("org.freedesktop.login1.Session"),
                            "Lock",
                            &(),
                        )
                        .await
                        .is_ok()
                    {
                        return Ok(json!({
                            "action": "lock",
                            "method": "logind_dbus",
                            "status": "dispatched",
                        }));
                    }
                }

                // 2. Fallback to launching `hyprlock` directly if present on PATH
                if let Some(hyprlock) = find_binary("hyprlock") {
                    tokio::process::Command::new(hyprlock)
                        .spawn()
                        .map_err(|e| {
                            SensorError::ServiceUnavailable(format!(
                                "Failed to launch hyprlock: {e}"
                            ))
                        })?;
                    return Ok(json!({
                        "action": "lock",
                        "method": "hyprlock",
                        "status": "dispatched",
                    }));
                }

                Err(SensorError::ServiceUnavailable(
                    "Unable to lock session via logind D-Bus and 'hyprlock' was not found"
                        .to_string(),
                ))
            }
            "suspend" | "reboot" | "poweroff" => {
                if !confirm {
                    return Err(SensorError::InvalidRequest(format!(
                        "Power action '{action}' requires explicit 'confirm: true' authorization"
                    )));
                }
                let conn = self.system_conn.as_ref().ok_or_else(|| {
                    SensorError::ServiceUnavailable(
                        "System D-Bus unavailable for logind power action".to_string(),
                    )
                })?;
                let method = match action {
                    "suspend" => "Suspend",
                    "reboot" => "Reboot",
                    "poweroff" => "PowerOff",
                    _ => unreachable!(),
                };
                conn.call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    method,
                    &(false,),
                )
                .await?;
                Ok(json!({
                    "action": action,
                    "method": format!("logind.{method}"),
                    "status": "dispatched",
                }))
            }
            other => Err(SensorError::InvalidRequest(format!(
                "Unsupported session action '{other}'. Expected: lock, suspend, reboot, poweroff"
            ))),
        }
    }
}

/// Parses `/proc/uptime` into whole seconds.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn parse_uptime(content: &str) -> Option<u64> {
    let first = content.split_whitespace().next()?;
    let secs = first.parse::<f64>().ok()?;
    if secs.is_finite() && secs >= 0.0 {
        Some(secs.floor() as u64)
    } else {
        None
    }
}

/// Parses `/proc/loadavg` into 1, 5, and 15-minute load averages.
#[must_use]
pub fn parse_loadavg(content: &str) -> Option<LoadAverage> {
    let mut parts = content.split_whitespace();
    let one_min = parts.next()?.parse::<f64>().ok()?;
    let five_min = parts.next()?.parse::<f64>().ok()?;
    let fifteen_min = parts.next()?.parse::<f64>().ok()?;
    Some(LoadAverage {
        one_min,
        five_min,
        fifteen_min,
    })
}

/// Parses `/proc/meminfo` into structured RAM and swap MiB metrics.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn parse_meminfo(content: &str) -> Option<MemoryInfo> {
    let mut mem_total_kb: Option<u64> = None;
    let mut mem_available_kb: Option<u64> = None;
    let mut mem_free_kb: Option<u64> = None;
    let mut swap_total_kb: u64 = 0;
    let mut swap_free_kb: u64 = 0;

    for line in content.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let val_kb = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok());
        let Some(kb) = val_kb else {
            continue;
        };
        match key.trim() {
            "MemTotal" => mem_total_kb = Some(kb),
            "MemAvailable" => mem_available_kb = Some(kb),
            "MemFree" => mem_free_kb = Some(kb),
            "SwapTotal" => swap_total_kb = kb,
            "SwapFree" => swap_free_kb = kb,
            _ => {}
        }
    }

    let total_kb = mem_total_kb?;
    let avail_kb = mem_available_kb.or(mem_free_kb).unwrap_or(0).min(total_kb);
    let used_kb = total_kb.saturating_sub(avail_kb);
    let swap_used_kb = swap_total_kb.saturating_sub(swap_free_kb);

    let used_percent = if total_kb > 0 {
        (((used_kb as f64) / (total_kb as f64)) * 100.0 * 10.0).round() / 10.0
    } else {
        0.0
    };

    Some(MemoryInfo {
        total_mb: total_kb / 1024,
        available_mb: avail_kb / 1024,
        used_mb: used_kb / 1024,
        used_percent: used_percent.clamp(0.0, 100.0),
        swap_total_mb: swap_total_kb / 1024,
        swap_used_mb: swap_used_kb / 1024,
    })
}

/// Reads hardware thermal sensors from Linux `hwmon` and `thermal_zone` sysfs directories.
#[must_use]
pub fn read_thermals_from(thermal_dir: &Path, hwmon_dir: &Path) -> Vec<ThermalReading> {
    let mut readings = Vec::new();

    // 1. Prefer hwmon entries (richer per-chip sensor labels)
    if let Ok(entries) = std::fs::read_dir(hwmon_dir) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let chip_name = std::fs::read_to_string(dir.join("name")).map_or_else(
                |_| entry.file_name().to_string_lossy().to_string(),
                |s| s.trim().to_string(),
            );

            if let Ok(files) = std::fs::read_dir(&dir) {
                for file in files.flatten() {
                    let fname = file.file_name().to_string_lossy().to_string();
                    if fname.starts_with("temp") && fname.ends_with("_input") {
                        let prefix = fname.trim_end_matches("_input");
                        let label_path = dir.join(format!("{prefix}_label"));
                        let sensor_label = std::fs::read_to_string(label_path)
                            .map_or_else(|_| prefix.to_string(), |s| s.trim().to_string());

                        if let Ok(raw) = std::fs::read_to_string(file.path()) {
                            if let Ok(millideg) = raw.trim().parse::<i64>() {
                                #[allow(clippy::cast_precision_loss)]
                                let celsius = ((millideg as f64) / 1000.0 * 10.0).round() / 10.0;
                                readings.push(ThermalReading {
                                    label: format!("{chip_name}/{sensor_label}"),
                                    source: "hwmon".to_string(),
                                    temp_celsius: celsius,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Fallback to thermal_zone* if no hwmon sensors were found
    if readings.is_empty() {
        if let Ok(entries) = std::fs::read_dir(thermal_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("thermal_zone") {
                    continue;
                }
                let dir = entry.path();
                let zone_type = std::fs::read_to_string(dir.join("type"))
                    .map_or(name, |s| s.trim().to_string());
                if let Ok(raw) = std::fs::read_to_string(dir.join("temp")) {
                    if let Ok(millideg) = raw.trim().parse::<i64>() {
                        #[allow(clippy::cast_precision_loss)]
                        let celsius = ((millideg as f64) / 1000.0 * 10.0).round() / 10.0;
                        readings.push(ThermalReading {
                            label: zone_type,
                            source: "thermal_zone".to_string(),
                            temp_celsius: celsius,
                        });
                    }
                }
            }
        }
    }

    readings.sort_by(|a, b| a.label.cmp(&b.label));
    readings
}

fn find_binary(name: &str) -> Option<PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let nix_std = PathBuf::from("/run/current-system/sw/bin").join(name);
    nix_std.is_file().then_some(nix_std)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_metrics() {
        assert_eq!(parse_uptime("3661.42 7200.00\n"), Some(3661));
        let load = parse_loadavg("0.42 0.85 1.12 2/412 12345\n");
        assert_eq!(
            load,
            Some(LoadAverage {
                one_min: 0.42,
                five_min: 0.85,
                fifteen_min: 1.12,
            })
        );

        let meminfo = "\
MemTotal:       16384000 kB
MemFree:         4096000 kB
MemAvailable:    8192000 kB
SwapTotal:       4096000 kB
SwapFree:        3072000 kB
";
        let mem = parse_meminfo(meminfo);
        assert!(mem.is_some());
        if let Some(m) = mem {
            assert_eq!(m.total_mb, 16000);
            assert_eq!(m.available_mb, 8000);
            assert_eq!(m.used_mb, 8000);
            assert!((m.used_percent - 50.0).abs() < 0.01);
            assert_eq!(m.swap_total_mb, 4000);
            assert_eq!(m.swap_used_mb, 1000);
        }
    }

    #[test]
    fn test_read_thermals_hwmon_and_fallback() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempfile::tempdir()?;
        let thermal_dir = tmp.path().join("thermal");
        let hwmon_dir = tmp.path().join("hwmon");

        let hm0 = hwmon_dir.join("hwmon0");
        std::fs::create_dir_all(&hm0)?;
        std::fs::write(hm0.join("name"), "coretemp\n")?;
        std::fs::write(hm0.join("temp1_label"), "Package id 0\n")?;
        std::fs::write(hm0.join("temp1_input"), "48500\n")?;

        let readings = read_thermals_from(&thermal_dir, &hwmon_dir);
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].label, "coretemp/Package id 0");
        assert!((readings[0].temp_celsius - 48.5).abs() < 0.01);

        // Now test fallback to thermal_zone when hwmon is empty
        let empty_hwmon = tmp.path().join("empty_hwmon");
        let tz0 = thermal_dir.join("thermal_zone0");
        std::fs::create_dir_all(&tz0)?;
        std::fs::write(tz0.join("type"), "cpu-thermal\n")?;
        std::fs::write(tz0.join("temp"), "52100\n")?;

        let tz_readings = read_thermals_from(&thermal_dir, &empty_hwmon);
        assert_eq!(tz_readings.len(), 1);
        assert_eq!(tz_readings[0].label, "cpu-thermal");
        assert!((tz_readings[0].temp_celsius - 52.1).abs() < 0.01);
        Ok(())
    }

    #[tokio::test]
    async fn test_session_control_requires_confirm_for_power_actions() {
        let client = SystemClient::new(None);
        for action in ["suspend", "reboot", "poweroff"] {
            let res = client.session_control(action, false).await;
            assert!(
                matches!(res, Err(SensorError::InvalidRequest(_))),
                "Power action '{action}' without confirm=true must be rejected"
            );
        }
        assert!(matches!(
            client.session_control("invalid_op", true).await,
            Err(SensorError::InvalidRequest(_))
        ));
    }
}
