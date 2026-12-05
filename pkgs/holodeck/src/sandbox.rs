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

use crate::worktree::{EphemeralWorktree, GitWorktreeConfig};

/// Configuration parameters for launching an ephemeral sandbox.
#[derive(Debug, Clone)]
pub struct SandboxConfig {
    /// Host directory mounted read-write as `/workspace`. If `None` and `worktree` is `None`,
    /// an ephemeral directory is created and deleted automatically upon exit.
    pub workspace: Option<PathBuf>,
    /// Ephemeral Git worktree configuration. When set, an isolated throwaway
    /// worktree is created from this repository and mounted as `/workspace`.
    pub worktree: Option<GitWorktreeConfig>,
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
            worktree: None,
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
    /// Git diff of changes made inside the ephemeral worktree, if enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_diff: Option<String>,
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

    // Check standard Nix profiles
    let default_profile = PathBuf::from("/nix/var/nix/profiles/default/bin/bwrap");
    if default_profile.is_file() {
        return Ok(default_profile);
    }

    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join(".nix-profile/bin/bwrap");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(HolodeckError::BubblewrapNotFound(
        "bwrap binary not found in /run/wrappers/bin or system PATH".to_string(),
    ))
}

pub use isolinear_core::path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path_str,
};
pub use isolinear_core::types::sandbox::{load_profile, load_profile_from_file, ProfileConfig};

/// Validates that a host workspace path strictly resides within allowed workspace roots
/// and does not expose sensitive host state, user home roots, or hidden dotfiles.
pub fn validate_workspace_path(path: &Path) -> Result<PathBuf> {
    isolinear_core::path::validate_workspace_path(path).map_err(Into::into)
}

/// Validates that an environment variable key is syntactically safe (`[A-Za-z_][A-Za-z0-9_]*`)
/// and does not override dangerous dynamic-linker, glibc, or shell-startup variables.
pub fn validate_env_key(key: &str) -> Result<()> {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => (),
        _ => {
            return Err(HolodeckError::InvalidConfig(format!(
                "Invalid environment variable name '{key}': must match [A-Za-z_][A-Za-z0-9_]*"
            )));
        }
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(HolodeckError::InvalidConfig(format!(
            "Invalid environment variable name '{key}': must match [A-Za-z_][A-Za-z0-9_]*"
        )));
    }
    let upper = key.to_ascii_uppercase();
    if upper.starts_with("LD_") {
        return Err(HolodeckError::InvalidConfig(format!(
            "Forbidden environment variable '{key}': dynamic linker LD_* overrides are blocked"
        )));
    }
    let blocked = [
        "GCONV_PATH",
        "GLIBC_TUNABLES",
        "HOSTALIASES",
        "LOCPATH",
        "MALLOC_TRACE",
        "BASH_ENV",
        "ENV",
        "PROMPT_COMMAND",
        "IFS",
    ];
    if blocked.contains(&upper.as_str()) {
        return Err(HolodeckError::InvalidConfig(format!(
            "Forbidden environment variable '{key}': dynamic linker, glibc, and shell startup overrides are blocked"
        )));
    }
    Ok(())
}

/// Validates a host-to-sandbox bind mount `(src, dest)` pair.
///
/// Rejects forbidden host paths, bare host temporary roots (`/tmp`, `/var/tmp`) that would
/// expose unrelated host session files, and protected container mount destinations.
pub fn validate_bind_mount(src: &Path, dest: &Path) -> Result<PathBuf> {
    let valid_src = validate_workspace_path(src)?;
    if valid_src == Path::new("/tmp") || valid_src == Path::new("/var/tmp") {
        return Err(HolodeckError::SecurityViolation(format!(
            "Refusing to bind bare host temp root '{}' into sandbox; bind a dedicated subdirectory instead",
            valid_src.display()
        )));
    }
    let protected_dests = [
        "/",
        "/tmp",
        "/run",
        "/var",
        "/etc",
        "/proc",
        "/dev",
        "/nix",
        "/nix/store",
        "/usr",
        "/bin",
        "/lib",
        "/lib64",
    ];
    if protected_dests.iter().any(|&p| dest == Path::new(p)) {
        return Err(HolodeckError::SecurityViolation(format!(
            "Refusing to bind over protected sandbox mount destination '{}'",
            dest.display()
        )));
    }
    Ok(valid_src)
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

    // Clear the host bwrap process environment completely AND use bwrap's `--clearenv` + `--setenv`
    // so caller-supplied variables are injected strictly inside the isolated guest namespace and
    // never influence bwrap itself on the host.
    cmd.env_clear();
    cmd.arg("--clearenv");
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".to_string());
    let lang = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".to_string());
    cmd.args([
        "--setenv",
        "PATH",
        "/bin:/usr/bin:/run/current-system/sw/bin",
    ]);
    cmd.args(["--setenv", "TERM", &term]);
    cmd.args(["--setenv", "LANG", &lang]);
    cmd.args(["--setenv", "USER", "holodeck"]);
    cmd.args(["--setenv", "HOME", "/workspace"]);

    for (k, v) in &config.env {
        cmd.args(["--setenv", k, v]);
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
#[allow(clippy::too_many_lines)]
pub async fn run_sandbox(mut config: SandboxConfig) -> Result<SandboxOutput> {
    if config.workspace.is_some() && config.worktree.is_some() {
        return Err(HolodeckError::InvalidConfig(
            "Cannot specify both 'workspace' and 'worktree' options".to_string(),
        ));
    }

    for (k, v) in &config.env {
        validate_env_key(k)?;
        if v.contains('\0') {
            return Err(HolodeckError::InvalidConfig(format!(
                "Environment variable '{k}' value cannot contain NUL bytes"
            )));
        }
    }

    let mut clean_read_only_binds = Vec::with_capacity(config.ro_binds.len());
    for (src, dest) in &config.ro_binds {
        let valid_src = validate_bind_mount(src, dest)?;
        clean_read_only_binds.push((valid_src, dest.clone()));
    }
    config.ro_binds = clean_read_only_binds;

    let mut clean_read_write_binds = Vec::with_capacity(config.rw_binds.len());
    for (src, dest) in &config.rw_binds {
        let valid_src = validate_bind_mount(src, dest)?;
        clean_read_write_binds.push((valid_src, dest.clone()));
    }
    config.rw_binds = clean_read_write_binds;

    let (workspace_path, _temp_guard, worktree_guard) = if let Some(ref wt_cfg) = config.worktree {
        let wt = EphemeralWorktree::create(wt_cfg).await?;
        let p = wt.path().to_path_buf();
        (p, None, Some(wt))
    } else {
        let (p, guard) = prepare_workspace(config.workspace.clone())?;
        (p, guard, None)
    };

    let bwrap = match discover_bwrap() {
        Ok(b) => b,
        Err(e) => {
            if let Some(mut wt) = worktree_guard {
                let _ = wt.cleanup().await;
            }
            return Err(e);
        }
    };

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
            if let Some(mut wt) = worktree_guard {
                let _ = wt.cleanup().await;
            }
            return Err(HolodeckError::SandboxExecution(format!(
                "Failed to wait for sandbox process: {e}"
            )));
        }
        Err(_) => {
            if let Some(mut wt) = worktree_guard {
                let _ = wt.cleanup().await;
            }
            return Err(HolodeckError::Timeout(format!(
                "Sandbox execution timed out after {} seconds",
                config.timeout_secs
            )));
        }
    };

    let worktree_diff = if let Some(mut wt) = worktree_guard {
        wt.cleanup().await.ok().flatten()
    } else {
        None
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
        worktree_diff,
    })
}
