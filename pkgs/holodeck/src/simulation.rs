//! NixOS `MicroVM` simulation and validation harness (`holodeck test-vm`).
//!
//! Synthesizes and boots a lightweight QEMU virtual machine to verify
//! declarative system changes and service health before applying to bare metal.

use crate::error::{HolodeckError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tracing::{debug, info, warn};

/// Configuration parameters for executing a `MicroVM` simulation.
#[derive(Debug, Clone)]
pub struct VmTestConfig {
    /// Nix Flake attribute reference to build (e.g. `.#vm` or `.#workstation`).
    pub flake_ref: String,
    /// Maximum seconds to wait for systemd boot target completion.
    pub timeout_secs: u64,
}

impl Default for VmTestConfig {
    fn default() -> Self {
        Self {
            flake_ref: ".#vm".to_string(),
            timeout_secs: 60,
        }
    }
}

/// Structured test report from a `MicroVM` boot simulation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmTestResult {
    /// Whether the simulation booted successfully and reached target state with zero critical unit failures.
    pub passed: bool,
    /// Measured boot duration in seconds, if parsed from systemd logs.
    pub boot_time_secs: Option<f64>,
    /// Any failed systemd units detected on the guest serial console during boot.
    #[serde(default)]
    pub failed_units_detected: Vec<String>,
    /// High-level summary of the simulation result.
    pub summary: String,
    /// Excerpt from serial console logs during boot.
    pub log_excerpt: String,
}

fn validate_flake_ref(flake_ref: &str) -> Result<()> {
    let trimmed = flake_ref.trim();
    if trimmed.is_empty() {
        return Err(HolodeckError::InvalidConfig(
            "Flake reference cannot be empty".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(HolodeckError::InvalidConfig(format!(
            "Flake reference cannot start with '-': '{trimmed}'"
        )));
    }
    for forbidden in [
        "http://", "https://", "git://", "ssh://", "github:", "gitlab:",
    ] {
        if trimmed.contains(forbidden) {
            return Err(HolodeckError::SecurityViolation(format!(
                "Remote flake references are forbidden for MicroVM simulation: '{trimmed}'"
            )));
        }
    }
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '/' || c == '#'
    }) {
        return Err(HolodeckError::InvalidConfig(format!(
            "Flake reference contains invalid characters: '{trimmed}'"
        )));
    }
    Ok(())
}

/// Discovers the path to the `nix` binary across system PATH and Nix profile locations.
pub fn discover_nix() -> Result<PathBuf> {
    // Check system PATH first
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("nix");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    // Check standard Nix installation paths
    for standard in [
        "/run/current-system/sw/bin/nix",
        "/nix/var/nix/profiles/default/bin/nix",
    ] {
        let candidate = PathBuf::from(standard);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    // Check user profile
    if let Ok(home) = std::env::var("HOME") {
        let user_candidate = PathBuf::from(home).join(".nix-profile/bin/nix");
        if user_candidate.is_file() {
            return Ok(user_candidate);
        }
    }

    Err(HolodeckError::VmBuild(
        "nix binary not found in PATH or standard profiles (/run/current-system/sw/bin, /nix/var/nix/profiles/default/bin)".to_string(),
    ))
}

/// Builds the NixOS `MicroVM` package and returns the path to the runner script.
pub async fn build_microvm(flake_ref: &str) -> Result<PathBuf> {
    validate_flake_ref(flake_ref)?;
    info!(flake = %flake_ref, "Building NixOS MicroVM simulation package");

    let vm_attr = if flake_ref.contains(".config.system.build.vm") {
        flake_ref.to_string()
    } else if let Some((base, target)) = flake_ref.split_once('#') {
        if target.starts_with("nixosConfigurations.") {
            format!("{base}#{target}.config.system.build.vm")
        } else {
            format!("{base}#nixosConfigurations.{target}.config.system.build.vm")
        }
    } else {
        format!("{flake_ref}.config.system.build.vm")
    };

    let nix_bin = discover_nix()?;
    let mut cmd = Command::new(&nix_bin);

    let mut path_dirs = Vec::new();
    if let Some(parent) = nix_bin.parent() {
        path_dirs.push(parent.to_path_buf());
    }
    path_dirs.push(PathBuf::from("/run/current-system/sw/bin"));
    path_dirs.push(PathBuf::from("/nix/var/nix/profiles/default/bin"));
    path_dirs.push(PathBuf::from("/bin"));
    path_dirs.push(PathBuf::from("/usr/bin"));
    if let Ok(existing_path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&existing_path) {
            if !path_dirs.contains(&dir) {
                path_dirs.push(dir);
            }
        }
    }
    let combined_path = std::env::join_paths(&path_dirs).unwrap_or_default();

    cmd.env_clear();
    cmd.env("PATH", combined_path);

    for key in [
        "HOME",
        "USER",
        "LOGNAME",
        "NIX_REMOTE",
        "NIX_SSL_CERT_FILE",
        "SSL_CERT_FILE",
        "NIX_CONFIG",
        "NIX_PATH",
        "TMPDIR",
    ] {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }

    cmd.args([
        "build",
        &vm_attr,
        "--no-link",
        "--print-out-paths",
        "--option",
        "post-build-hook",
        "",
        "--option",
        "sandbox",
        "true",
    ]);

    let build_timeout_secs = std::env::var("ISOLINEAR_VM_BUILD_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map_or(900, |v| v.clamp(60, 3600));
    let build_timeout = std::time::Duration::from_secs(build_timeout_secs);
    let build_output = match tokio::time::timeout(build_timeout, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            return Err(HolodeckError::VmBuild(format!(
                "Failed to execute 'nix build': {e}"
            )));
        }
        Err(_) => {
            return Err(HolodeckError::Timeout(format!(
                "MicroVM build timed out after {build_timeout_secs} seconds"
            )));
        }
    };

    if !build_output.status.success() {
        let err = String::from_utf8_lossy(&build_output.stderr);
        return Err(HolodeckError::VmBuild(format!(
            "MicroVM build failed (exit code {}): {err}",
            build_output.status.code().unwrap_or(-1)
        )));
    }

    let out_path_str = String::from_utf8_lossy(&build_output.stdout);
    let vm_drv_path = PathBuf::from(out_path_str.trim());
    let vm_bin_dir = vm_drv_path.join("bin");
    find_runner_script(&vm_bin_dir)
}

/// Builds and runs a NixOS `MicroVM` simulation to validate system configuration.
#[allow(clippy::too_many_lines)]
pub async fn simulate_vm(config: VmTestConfig) -> Result<VmTestResult> {
    let runner_script = build_microvm(&config.flake_ref).await?;

    info!(runner = %runner_script.display(), "Executing MicroVM simulation");

    let temp_dir = tempfile::Builder::new()
        .prefix("holodeck-sim-")
        .tempdir()
        .map_err(|e| HolodeckError::VmExecution(format!("Failed to create temp VM dir: {e}")))?;

    let mut child = spawn_vm(&runner_script, temp_dir.path())?;

    let stdout = child.stdout.take().ok_or_else(|| {
        HolodeckError::VmExecution("Failed to capture VM stdout stream".to_string())
    })?;

    let stderr = child.stderr.take().ok_or_else(|| {
        HolodeckError::VmExecution("Failed to capture VM stderr stream".to_string())
    })?;

    let stderr_task = spawn_stderr_drain(stderr);

    let mut reader = BufReader::new(stdout).lines();
    let start_instant = Instant::now();
    let timeout_duration = std::time::Duration::from_secs(config.timeout_secs);

    let mut log_lines = Vec::new();
    let mut failed_units_detected: Vec<String> = Vec::new();
    let mut boot_time_secs = None;
    let mut reached_target = false;

    let boot_future = async {
        while let Ok(Some(line)) = reader.next_line().await {
            let clean_line = strip_ansi_escapes(&line);
            debug!(vm_console = %clean_line);
            if let Some(unit) = detect_failed_unit_from_console_line(&clean_line) {
                if !failed_units_detected.contains(&unit) {
                    failed_units_detected.push(unit);
                }
            }
            log_lines.push(clean_line.clone());
            if log_lines.len() > 100 {
                log_lines.remove(0);
            }

            if clean_line.contains("Startup finished in") {
                boot_time_secs = parse_startup_finished(&clean_line);
                reached_target = true;
                break;
            }

            if clean_line.contains("Reached target Multi-User System")
                || clean_line.contains("Reached target Graphical Interface")
                || clean_line.contains("Started ISOLinear Sensor Array MCP Telemetry Daemon")
            {
                reached_target = true;
                break;
            }
        }
    };

    let timed_out = tokio::time::timeout(timeout_duration, boot_future)
        .await
        .is_err();

    terminate_child(child).await;

    if timed_out {
        warn!(
            "MicroVM simulation timed out after {}s",
            config.timeout_secs
        );
        let stderr_lines: Vec<String> = stderr_task.await.unwrap_or_default();
        let log_excerpt = if log_lines.is_empty() {
            stderr_lines.join("\n")
        } else {
            log_lines.join("\n")
        };
        return Ok(VmTestResult {
            passed: false,
            boot_time_secs: None,
            failed_units_detected,
            summary: format!(
                "MicroVM simulation timed out after {}s",
                config.timeout_secs
            ),
            log_excerpt,
        });
    }

    let stderr_lines: Vec<String> = stderr_task.await.unwrap_or_default();

    let elapsed = Instant::now().saturating_duration_since(start_instant);
    let duration_secs = elapsed.as_secs_f64();
    let passed = reached_target && failed_units_detected.is_empty();

    let summary = if passed {
        format!(
            "MicroVM simulation PASSED in {:.2}s. All system targets verified with zero unit failures.",
            boot_time_secs.unwrap_or(duration_secs)
        )
    } else if !failed_units_detected.is_empty() {
        format!(
            "MicroVM simulation FAILED: guest unit failures detected ({}).",
            failed_units_detected.join(", ")
        )
    } else {
        "MicroVM simulation failed to reach active state.".to_string()
    };

    let log_excerpt = if log_lines.is_empty() {
        stderr_lines.join("\n")
    } else {
        log_lines.join("\n")
    };

    Ok(VmTestResult {
        passed,
        boot_time_secs: if passed {
            boot_time_secs.or(Some(duration_secs))
        } else {
            None
        },
        failed_units_detected,
        summary,
        log_excerpt,
    })
}

async fn terminate_child(mut child: tokio::process::Child) {
    if let Some(pid) = child.id() {
        let _ = Command::new("kill")
            .args(["-TERM", &format!("-{pid}")])
            .output()
            .await;

        let wait_res =
            tokio::time::timeout(std::time::Duration::from_millis(500), child.wait()).await;

        if wait_res.is_err() {
            let _ = Command::new("kill")
                .args(["-KILL", &format!("-{pid}")])
                .output()
                .await;
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    } else {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

fn spawn_vm(runner_script: &Path, temp_dir: &Path) -> Result<tokio::process::Child> {
    let disk_image = temp_dir.join("sim-disk.qcow2");
    let mut cmd = Command::new(runner_script);
    cmd.kill_on_drop(true);
    cmd.process_group(0);
    cmd.env("NIX_DISK_IMAGE", &disk_image);
    cmd.env("TMPDIR", temp_dir);
    cmd.env("USE_TMPDIR", "1");
    cmd.env("QEMU_KERNEL_PARAMS", "console=ttyS0,115200");
    // Do NOT duplicate `-serial stdio` when the NixOS runner already enables `-nographic`,
    // which causes QEMU to fail with "cannot use stdio by multiple character devices".
    cmd.env("QEMU_OPTS", "-monitor none");
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    cmd.spawn().map_err(|e| {
        HolodeckError::VmExecution(format!(
            "Failed to spawn VM runner {}: {e}",
            runner_script.display()
        ))
    })
}

fn spawn_stderr_drain(stderr: tokio::process::ChildStderr) -> tokio::task::JoinHandle<Vec<String>> {
    tokio::spawn(async move {
        let mut err_reader = BufReader::new(stderr).lines();
        let mut err_lines = Vec::new();
        while let Ok(Some(line)) = err_reader.next_line().await {
            debug!(vm_stderr = %line);
            err_lines.push(line);
            if err_lines.len() > 100 {
                err_lines.remove(0);
            }
        }
        err_lines
    })
}

fn find_runner_script(bin_dir: &Path) -> Result<PathBuf> {
    if !bin_dir.is_dir() {
        return Err(HolodeckError::VmBuild(format!(
            "Directory {} does not exist",
            bin_dir.display()
        )));
    }

    let entries = std::fs::read_dir(bin_dir)?;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("run-") && name.ends_with("-vm") {
                return Ok(path);
            }
        }
    }

    Err(HolodeckError::VmBuild(format!(
        "No 'run-*-vm' executable script found in {}",
        bin_dir.display()
    )))
}

/// Strips ANSI CSI (`\x1b[...<letter>`) and OSC (`\x1b]...(\x07|\x1b\\)`) escape sequences
/// from guest serial console output so colored systemd status lines match reliably.
#[must_use]
pub fn strip_ansi_escapes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let _ = chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            }
        } else if ch != '\r' {
            out.push(ch);
        }
    }
    out
}

/// Extracts a failed systemd unit name from a guest serial console log line, if present.
#[must_use]
pub fn detect_failed_unit_from_console_line(line: &str) -> Option<String> {
    if let Some(idx) = line.find("[FAILED] Failed to start ") {
        let rest = line[idx + "[FAILED] Failed to start ".len()..].trim();
        let cleaned = rest.trim_end_matches('.');
        if !cleaned.is_empty() {
            return Some(cleaned.to_string());
        }
    }
    if line.contains("entered failed state") || line.contains("Failed with result") {
        for tok in line.split_whitespace() {
            let cleaned = tok.trim_matches(|c: char| matches!(c, ':' | ',' | '\'' | '"' | '.'));
            if std::path::Path::new(cleaned).extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("service")
                    || e.eq_ignore_ascii_case("socket")
                    || e.eq_ignore_ascii_case("target")
            }) {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

/// Parses boot duration from systemd `Startup finished in ...` console log lines.
#[must_use]
pub fn parse_startup_finished(line: &str) -> Option<f64> {
    if let Some(idx) = line.rfind("= ") {
        let rest = &line[idx + 2..];
        if let Some(sec_idx) = rest.find('s') {
            if let Ok(val) = rest[..sec_idx].trim().parse::<f64>() {
                return Some(val);
            }
        }
    }
    if let Some(idx) = line.find("Startup finished in ") {
        let rest = &line[idx + "Startup finished in ".len()..];
        if let Some(sec_idx) = rest.find('s') {
            if let Ok(val) = rest[..sec_idx].trim().parse::<f64>() {
                return Some(val);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_failed_unit_from_console_line() {
        assert_eq!(
            detect_failed_unit_from_console_line(
                "[FAILED] Failed to start ISOLinear Sensor Array."
            ),
            Some("ISOLinear Sensor Array".to_string())
        );
        assert_eq!(
            detect_failed_unit_from_console_line(
                "systemd[1]: nginx.service: Failed with result 'exit-code'."
            ),
            Some("nginx.service".to_string())
        );
        assert_eq!(
            detect_failed_unit_from_console_line("[  OK  ] Reached target Multi-User System."),
            None
        );

        // Real ANSI-colored systemd output captured from live NixOS VM serial boot
        let ansi_ok =
            "[\x1b[0;32m  OK  \x1b[0m] Reached target \x1b[0;1;39mMulti-User System\x1b[0m.\r";
        let clean_ok = strip_ansi_escapes(ansi_ok);
        assert!(clean_ok.contains("Reached target Multi-User System"));
        assert_eq!(detect_failed_unit_from_console_line(&clean_ok), None);

        let ansi_fail =
            "[\x1b[0;1;31mFAILED\x1b[0m] Failed to start \x1b[0;1;39mbroken.service\x1b[0m.\r";
        let clean_fail = strip_ansi_escapes(ansi_fail);
        assert_eq!(
            detect_failed_unit_from_console_line(&clean_fail),
            Some("broken.service".to_string())
        );
    }
}
