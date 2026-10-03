//! Hermetic Bubblewrap execution sandbox.
//!
//! Enforces host inviolability by isolating untrusted code, background agents,
//! and generative builds from user credentials, SSH keys, browser storage,
//! and persistent partitions.

use crate::error::{HolodeckError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tempfile::TempDir;
use tokio::process::Command;
use tracing::{debug, info};

/// Configuration parameters for launching an ephemeral sandbox.
#[derive(Debug, Clone)]
pub struct SandboxConfig {
    /// Host directory mounted read-write as `/workspace`. If `None`, an ephemeral
    /// directory is created and deleted automatically upon exit.
    pub workspace: Option<PathBuf>,
    /// Whether to enable outbound network connectivity (default: false, offline).
    pub network: bool,
    /// Additional environment variables explicitly exposed to the sandbox.
    pub env: HashMap<String, String>,
    /// Additional read-only directory binds `(host_source, sandbox_dest)`.
    pub ro_binds: Vec<(PathBuf, PathBuf)>,
    /// Additional read-write directory binds `(host_source, sandbox_dest)`.
    pub rw_binds: Vec<(PathBuf, PathBuf)>,
    /// Command and arguments to execute inside the sandbox.
    pub command: Vec<String>,
    /// Maximum execution duration in seconds before terminating the sandbox (default: 120s).
    pub timeout_secs: u64,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            workspace: None,
            network: false,
            env: HashMap::new(),
            ro_binds: Vec::new(),
            rw_binds: Vec::new(),
            command: vec!["/bin/sh".to_string()],
            timeout_secs: 120,
        }
    }
}

/// Output captured from a completed sandbox execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxOutput {
    /// Process exit code (0 indicates success).
    pub exit_code: i32,
    /// Standard output stream bytes decoded as UTF-8.
    pub stdout: String,
    /// Standard error stream bytes decoded as UTF-8.
    pub stderr: String,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
}

/// Discovers the path to the `bwrap` binary.
pub fn discover_bwrap() -> Result<PathBuf> {
    // Check NixOS setuid wrapper first
    let wrapper = PathBuf::from("/run/wrappers/bin/bwrap");
    if wrapper.exists() {
        return Ok(wrapper);
    }

    // Check system PATH
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("bwrap");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    // Direct store path check
    let fallback = PathBuf::from("/run/current-system/sw/bin/bwrap");
    if fallback.exists() {
        return Ok(fallback);
    }

    Err(HolodeckError::BubblewrapNotFound(
        "bwrap binary not found in /run/wrappers/bin or system PATH".to_string(),
    ))
}

/// Validates that a host workspace path strictly resides within allowed workspace roots
/// and does not expose sensitive host state, user home roots, or hidden dotfiles.
pub fn validate_workspace_path(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(HolodeckError::SecurityViolation(
            "Workspace path cannot be empty".to_string(),
        ));
    }

    let canonical = if path.exists() {
        path.canonicalize().map_err(|e| {
            HolodeckError::SecurityViolation(format!(
                "Failed to resolve workspace path '{}': {e}",
                path.display()
            ))
        })?
    } else {
        // Resolve parent hierarchy to prevent symlink traversal
        let mut cur = path.to_path_buf();
        let mut subparts = Vec::new();
        while !cur.exists() {
            if let Some(file_name) = cur.file_name() {
                subparts.push(file_name.to_os_string());
                if let Some(parent) = cur.parent() {
                    cur = parent.to_path_buf();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let mut resolved = if cur.exists() {
            cur.canonicalize().map_err(|e| {
                HolodeckError::SecurityViolation(format!("Failed to resolve ancestor path: {e}"))
            })?
        } else {
            return Err(HolodeckError::SecurityViolation(format!(
                "Invalid workspace base path: {}",
                path.display()
            )));
        };
        for part in subparts.into_iter().rev() {
            resolved.push(part);
        }
        resolved
    };

    // 1. Reject forbidden host roots
    if canonical == Path::new("/")
        || canonical == Path::new("/root")
        || canonical == Path::new("/boot")
        || canonical == Path::new("/etc")
        || canonical == Path::new("/sys")
        || canonical == Path::new("/proc")
        || canonical == Path::new("/dev")
        || canonical == Path::new("/run")
        || canonical == Path::new("/persist")
        || canonical.starts_with("/persist")
        || canonical.starts_with("/etc")
        || canonical.starts_with("/root")
    {
        return Err(HolodeckError::SecurityViolation(format!(
            "Workspace path '{}' is a protected host system path; access denied",
            canonical.display()
        )));
    }

    // 2. Reject sensitive credentials or hidden dotfile components
    let is_tmp = is_temp_path(&canonical);
    for component in canonical.components() {
        if let std::path::Component::Normal(c) = component {
            let comp_str = c.to_string_lossy();
            if comp_str == ".ssh"
                || comp_str == ".gnupg"
                || comp_str == ".aws"
                || comp_str == "secrets"
                || (!is_tmp && comp_str.starts_with('.'))
                || (is_tmp && comp_str.starts_with('.') && !comp_str.starts_with(".tmp"))
            {
                return Err(HolodeckError::SecurityViolation(format!(
                    "Workspace path '{}' contains sensitive/hidden component '{comp_str}'; access denied",
                    canonical.display()
                )));
            }
        }
    }

    // 3. Strict allowlist validation
    let is_allowed_project = is_within_allowed_project_dir(&canonical);

    if !is_tmp && !is_allowed_project {
        return Err(HolodeckError::SecurityViolation(format!(
            "Workspace path '{}' is outside allowed development directories. Workspaces must reside under /tmp or ~/{{workspace, src, git, projects, dev, code}}",
            canonical.display()
        )));
    }

    Ok(canonical)
}

fn is_temp_path(path: &Path) -> bool {
    if path.starts_with("/tmp") || path.starts_with("/var/tmp") || path.starts_with("/build") {
        return true;
    }
    let system_temp = std::env::temp_dir();
    if system_temp != Path::new("/") && path.starts_with(&system_temp) {
        return true;
    }
    if let Some(tmpdir) = std::env::var_os("TMPDIR") {
        let p = Path::new(&tmpdir);
        if p != Path::new("/") && path.starts_with(p) {
            return true;
        }
    }
    false
}

fn is_within_allowed_project_dir(path: &Path) -> bool {
    const ALLOWED_SUBDIRS: &[&str] = &["workspace", "src", "git", "projects", "dev", "code"];

    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        if let Ok(rel) = path.strip_prefix(&home_path) {
            if let Some(first) = rel.components().next() {
                let first_str = first.as_os_str().to_string_lossy();
                if ALLOWED_SUBDIRS.iter().any(|&d| d == first_str) {
                    return true;
                }
            }
        }
    }

    if let Ok(rel) = path.strip_prefix("/home") {
        let mut comps = rel.components();
        let _user = comps.next();
        if let Some(project_root) = comps.next() {
            let root_str = project_root.as_os_str().to_string_lossy();
            if ALLOWED_SUBDIRS.iter().any(|&d| d == root_str) {
                return true;
            }
        }
    }

    false
}

fn prepare_workspace(workspace: Option<PathBuf>) -> Result<(PathBuf, Option<TempDir>)> {
    if let Some(ws) = workspace {
        let validated = validate_workspace_path(&ws)?;
        if !validated.exists() {
            std::fs::create_dir_all(&validated).map_err(|e| {
                HolodeckError::SandboxExecution(format!(
                    "Failed to create workspace directory {}: {e}",
                    validated.display()
                ))
            })?;
        }
        Ok((validated, None))
    } else {
        let tmp = tempfile::Builder::new()
            .prefix("holodeck-ws-")
            .tempdir()
            .map_err(|e| {
                HolodeckError::SandboxExecution(format!(
                    "Failed to create ephemeral workspace: {e}"
                ))
            })?;
        let path = tmp.path().to_path_buf();
        Ok((path, Some(tmp)))
    }
}

fn prepare_etc_dir() -> Result<TempDir> {
    let etc_dir = tempfile::Builder::new()
        .prefix("holodeck-etc-")
        .tempdir()
        .map_err(|e| {
            HolodeckError::SandboxExecution(format!("Failed to create temp etc dir: {e}"))
        })?;

    let passwd_content =
        "root:x:0:0:root:/root:/bin/sh\nholodeck:x:1000:1000:Holodeck User:/workspace:/bin/sh\n";
    let group_content = "root:x:0:\nholodeck:x:1000:\n";

    std::fs::write(etc_dir.path().join("passwd"), passwd_content)?;
    std::fs::write(etc_dir.path().join("group"), group_content)?;
    Ok(etc_dir)
}

fn configure_bwrap_cmd(
    bwrap: &Path,
    config: &SandboxConfig,
    workspace_path: &Path,
    etc_dir: &Path,
) -> Command {
    let mut cmd = Command::new(bwrap);
    cmd.kill_on_drop(true);

    cmd.args(["--ro-bind", "/nix/store", "/nix/store"]);
    if Path::new("/run/current-system/sw").exists() {
        cmd.args(["--ro-bind", "/run/current-system/sw", "/usr"]);
    } else if Path::new("/usr").exists() {
        cmd.args(["--ro-bind", "/usr", "/usr"]);
    }

    cmd.args(["--symlink", "usr/bin", "/bin"]);
    if Path::new("/usr/lib").exists() {
        cmd.args(["--symlink", "usr/lib", "/lib"]);
    }
    if Path::new("/usr/lib64").exists() {
        cmd.args(["--symlink", "usr/lib64", "/lib64"]);
    }

    cmd.args(["--proc", "/proc"]);
    cmd.args(["--dev", "/dev"]);
    cmd.args(["--tmpfs", "/tmp"]);
    cmd.args(["--tmpfs", "/run"]);
    if Path::new("/run/current-system/sw").exists() {
        cmd.args([
            "--ro-bind",
            "/run/current-system/sw",
            "/run/current-system/sw",
        ]);
    }
    cmd.args(["--tmpfs", "/var"]);
    cmd.args(["--dir", "/etc"]);

    cmd.args([
        "--ro-bind",
        &etc_dir.join("passwd").to_string_lossy(),
        "/etc/passwd",
    ]);
    cmd.args([
        "--ro-bind",
        &etc_dir.join("group").to_string_lossy(),
        "/etc/group",
    ]);

    if config.network {
        if Path::new("/etc/resolv.conf").exists() {
            cmd.args(["--ro-bind", "/etc/resolv.conf", "/etc/resolv.conf"]);
        }
        if Path::new("/etc/ssl").exists() {
            cmd.args(["--ro-bind", "/etc/ssl", "/etc/ssl"]);
        }
        if Path::new("/etc/static/ssl").exists() {
            cmd.args(["--ro-bind", "/etc/static/ssl", "/etc/static/ssl"]);
        }
    }

    for (src, dest) in &config.ro_binds {
        cmd.args(["--ro-bind", &src.to_string_lossy(), &dest.to_string_lossy()]);
    }
    for (src, dest) in &config.rw_binds {
        cmd.args(["--bind", &src.to_string_lossy(), &dest.to_string_lossy()]);
    }

    cmd.args(["--bind", &workspace_path.to_string_lossy(), "/workspace"]);
    cmd.args(["--chdir", "/workspace"]);
    cmd.args(["--die-with-parent"]);
    cmd.args(["--new-session"]);
    cmd.arg("--unshare-all");
    if config.network {
        cmd.arg("--share-net");
    }

    cmd.env_clear();
    cmd.env("PATH", "/bin:/usr/bin:/run/current-system/sw/bin");
    cmd.env(
        "TERM",
        std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".to_string()),
    );
    cmd.env(
        "LANG",
        std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".to_string()),
    );
    cmd.env("USER", "holodeck");
    cmd.env("HOME", "/workspace");

    for (k, v) in &config.env {
        cmd.env(k, v);
    }

    cmd.arg("--");
    if config.command.is_empty() {
        cmd.arg("/bin/sh");
    } else {
        cmd.args(&config.command);
    }

    cmd
}

/// Runs a command inside a hermetic Bubblewrap container.
pub async fn run_sandbox(config: SandboxConfig) -> Result<SandboxOutput> {
    let bwrap = discover_bwrap()?;
    let (workspace_path, _temp_guard) = prepare_workspace(config.workspace.clone())?;
    let etc_dir = prepare_etc_dir()?;

    info!(
        workspace = %workspace_path.display(),
        network = config.network,
        "Launching hermetic Holodeck sandbox"
    );

    let mut cmd = configure_bwrap_cmd(&bwrap, &config, &workspace_path, etc_dir.path());
    debug!("Executing bwrap command: {:?}", cmd);
    let start_instant = Instant::now();

    let child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            HolodeckError::SandboxExecution(format!("Failed to spawn sandbox process: {e}"))
        })?;

    let timeout_duration = std::time::Duration::from_secs(config.timeout_secs);
    let wait_res = tokio::time::timeout(timeout_duration, child.wait_with_output()).await;

    let output = match wait_res {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            return Err(HolodeckError::SandboxExecution(format!(
                "Failed to wait for sandbox process: {e}"
            )));
        }
        Err(_) => {
            return Err(HolodeckError::Timeout(format!(
                "Sandbox execution timed out after {} seconds",
                config.timeout_secs
            )));
        }
    };

    let elapsed = Instant::now().saturating_duration_since(start_instant);
    let duration_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let exit_code = output.status.code().unwrap_or(-1);

    Ok(SandboxOutput {
        exit_code,
        stdout,
        stderr,
        duration_ms,
    })
}
