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
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tracing::{debug, info};

use crate::worktree::{EphemeralWorktree, GitWorktreeConfig};

/// Default per-stream output cap (1 MiB) preventing runaway child stdout/stderr from exhausting RAM.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 1_048_576;

/// Resource containment caps enforced on a Holodeck sandbox execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLimits {
    /// Maximum bytes retained per stdout/stderr stream (default: 1 MiB).
    pub max_output_bytes: usize,
    /// Optional virtual memory / address-space limit in MiB (`ulimit -v`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory_mb: Option<u64>,
    /// Optional CPU time limit in seconds (`ulimit -t`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cpu_secs: Option<u64>,
    /// Optional max process/thread count limit (`ulimit -u`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_pids: Option<u64>,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_memory_mb: None,
            max_cpu_secs: None,
            max_pids: None,
        }
    }
}

impl ResourceLimits {
    /// Returns true if any kernel `ulimit` cap (`max_memory_mb`, `max_cpu_secs`, `max_pids`) is configured.
    #[must_use]
    pub const fn has_rlimits(&self) -> bool {
        self.max_memory_mb.is_some() || self.max_cpu_secs.is_some() || self.max_pids.is_some()
    }
}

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
    /// Whether to forward only the host Wayland compositor socket and `/dev/dri` into the
    /// sandbox so untrusted GUI viewers can render windows without accessing host credentials.
    pub allow_wayland: bool,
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
    /// Resource and output containment limits enforced on the sandbox process.
    pub limits: ResourceLimits,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            workspace: None,
            worktree: None,
            network: false,
            allow_wayland: false,
            env: HashMap::new(),
            ro_binds: Vec::new(),
            rw_binds: Vec::new(),
            command: vec!["/bin/sh".to_string()],
            timeout_secs: 120,
            limits: ResourceLimits::default(),
        }
    }
}

/// Output captured from a completed sandbox execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxOutput {
    /// Process exit code (0 indicates success).
    pub exit_code: i32,
    /// Standard output stream bytes decoded as UTF-8 (bounded by `max_output_bytes`).
    pub stdout: String,
    /// Standard error stream bytes decoded as UTF-8 (bounded by `max_output_bytes`).
    pub stderr: String,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
    /// Whether stdout exceeded `max_output_bytes` and was truncated.
    #[serde(default)]
    pub stdout_truncated: bool,
    /// Whether stderr exceeded `max_output_bytes` and was truncated.
    #[serde(default)]
    pub stderr_truncated: bool,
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

#[allow(clippy::too_many_lines)]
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
    let machine_id_path = etc_dir.join("machine-id");
    if machine_id_path.is_file() {
        cmd.args([
            "--ro-bind",
            &machine_id_path.to_string_lossy(),
            "/etc/machine-id",
        ]);
    }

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

    cmd.args(["--bind", &workspace_path.to_string_lossy(), "/workspace"]);
    for (src, dest) in &config.ro_binds {
        cmd.args(["--ro-bind", &src.to_string_lossy(), &dest.to_string_lossy()]);
    }
    for (src, dest) in &config.rw_binds {
        cmd.args(["--bind", &src.to_string_lossy(), &dest.to_string_lossy()]);
    }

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

    if config.allow_wayland {
        configure_wayland_binds(&mut cmd);
    }

    cmd.arg("--");
    let effective_cmd: Vec<String> = if config.command.is_empty() {
        vec!["/bin/sh".to_string()]
    } else {
        config.command.clone()
    };

    if config.limits.has_rlimits() {
        let mut rlimit_clauses = Vec::new();
        if let Some(mem_mb) = config.limits.max_memory_mb {
            let kb = mem_mb.saturating_mul(1024);
            rlimit_clauses.push(format!("ulimit -v {kb} 2>/dev/null || true"));
        }
        if let Some(cpu_secs) = config.limits.max_cpu_secs {
            rlimit_clauses.push(format!("ulimit -t {cpu_secs} 2>/dev/null || true"));
        }
        if let Some(pids) = config.limits.max_pids {
            rlimit_clauses.push(format!("ulimit -u {pids} 2>/dev/null || true"));
        }
        rlimit_clauses.push("exec \"$@\"".to_string());
        cmd.args(["/bin/sh", "-c", &rlimit_clauses.join("; "), "--"]);
    }
    cmd.args(&effective_cmd);

    cmd
}

/// Reads an async stream up to `max_bytes`, draining any excess so the child never stalls on a full pipe.
async fn read_bounded_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    max_bytes: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut captured = Vec::with_capacity(max_bytes.min(65_536));
    let mut buf = vec![0u8; 8192];
    let mut truncated = false;

    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if captured.len() < max_bytes {
            let remaining = max_bytes - captured.len();
            let take = n.min(remaining);
            captured.extend_from_slice(&buf[..take]);
            if n > remaining {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }

    Ok((captured, truncated))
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

    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            HolodeckError::SandboxExecution(format!("Failed to spawn sandbox process: {e}"))
        })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let max_bytes = config.limits.max_output_bytes.max(1024);

    let timeout_duration = std::time::Duration::from_secs(config.timeout_secs);
    let wait_fut = async {
        let stdout_task = async {
            if let Some(out) = stdout_pipe {
                read_bounded_stream(out, max_bytes).await
            } else {
                Ok((Vec::new(), false))
            }
        };
        let stderr_task = async {
            if let Some(err) = stderr_pipe {
                read_bounded_stream(err, max_bytes).await
            } else {
                Ok((Vec::new(), false))
            }
        };
        let (status_res, out_res, err_res) = tokio::join!(child.wait(), stdout_task, stderr_task);
        let status = status_res?;
        let (out_bytes, out_trunc) = out_res?;
        let (err_bytes, err_trunc) = err_res?;
        std::io::Result::Ok((status, out_bytes, out_trunc, err_bytes, err_trunc))
    };

    let wait_res = tokio::time::timeout(timeout_duration, wait_fut).await;

    let (status, out_bytes, stdout_truncated, err_bytes, stderr_truncated) = match wait_res {
        Ok(Ok(tuple)) => tuple,
        Ok(Err(e)) => {
            if let Some(mut wt) = worktree_guard {
                let _ = wt.cleanup().await;
            }
            return Err(HolodeckError::SandboxExecution(format!(
                "Failed to wait for sandbox process: {e}"
            )));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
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

    let mut stdout = String::from_utf8_lossy(&out_bytes).to_string();
    if stdout_truncated {
        stdout.push_str("\n...[stdout truncated at resource limit]...");
    }
    let mut stderr = String::from_utf8_lossy(&err_bytes).to_string();
    if stderr_truncated {
        stderr.push_str("\n...[stderr truncated at resource limit]...");
    }
    let exit_code = status.code().unwrap_or(-1);

    Ok(SandboxOutput {
        exit_code,
        stdout,
        stderr,
        duration_ms,
        stdout_truncated,
        stderr_truncated,
        worktree_diff,
    })
}

/// Validates and binds ONLY the active Wayland compositor socket + `/dev/dri` + fontconfig
/// into a Bubblewrap command (never mounting the whole `XDG_RUNTIME_DIR` or host credentials).
fn configure_wayland_binds(cmd: &mut Command) {
    let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") else {
        return;
    };
    let Ok(display) = std::env::var("WAYLAND_DISPLAY") else {
        return;
    };
    let display = display.trim();
    if display.is_empty()
        || display.contains('/')
        || display.contains("..")
        || display.contains('\0')
    {
        return;
    }
    let host_sock = PathBuf::from(&runtime_dir).join(display);
    if !host_sock.exists() {
        return;
    }
    let guest_runtime = "/run/user/1000";
    let guest_sock = format!("{guest_runtime}/{display}");
    cmd.args(["--dir", guest_runtime]);
    cmd.args(["--bind", &host_sock.to_string_lossy(), &guest_sock]);
    if Path::new("/dev/dri").exists() {
        cmd.args(["--dev-bind", "/dev/dri", "/dev/dri"]);
    }
    if Path::new("/etc/fonts").exists() {
        cmd.args(["--ro-bind", "/etc/fonts", "/etc/fonts"]);
    }
    cmd.args(["--setenv", "XDG_RUNTIME_DIR", guest_runtime]);
    cmd.args(["--setenv", "WAYLAND_DISPLAY", display]);
    cmd.args(["--setenv", "QT_QPA_PLATFORM", "wayland"]);
    cmd.args(["--setenv", "GDK_BACKEND", "wayland"]);
    cmd.args(["--setenv", "MOZ_ENABLE_WAYLAND", "1"]);
    cmd.args(["--setenv", "NIXOS_OZONE_WL", "1"]);
}

/// Spawns a detached Bubblewrap sandbox (ideal for Wayland-forwarded GUI viewers launched by
/// `isolinear-open`), returning the spawned child PID immediately without waiting for exit.
pub fn spawn_sandbox_detached(mut config: SandboxConfig) -> Result<u32> {
    if config.command.is_empty() {
        return Err(HolodeckError::InvalidConfig(
            "Sandbox command cannot be empty".to_string(),
        ));
    }
    for k in config.env.keys() {
        validate_env_key(k)?;
    }

    let mut read_only_binds = Vec::with_capacity(config.ro_binds.len());
    for (src, dest) in &config.ro_binds {
        let valid_src = validate_bind_mount(src, dest)?;
        read_only_binds.push((valid_src, dest.clone()));
    }
    config.ro_binds = read_only_binds;

    let mut writable_binds = Vec::with_capacity(config.rw_binds.len());
    for (src, dest) in &config.rw_binds {
        let valid_src = validate_bind_mount(src, dest)?;
        writable_binds.push((valid_src, dest.clone()));
    }
    config.rw_binds = writable_binds;

    let bwrap = discover_bwrap()?;
    let runtime_root = std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("isolinear-holodeck-detached");
    let etc_dir = runtime_root.join("etc");
    let ws_dir = if let Some(ws) = config.workspace.clone() {
        validate_workspace_path(&ws)?
    } else {
        runtime_root.join("workspace")
    };
    std::fs::create_dir_all(&etc_dir)?;
    std::fs::create_dir_all(&ws_dir)?;
    std::fs::write(
        etc_dir.join("passwd"),
        "root:x:0:0:root:/root:/bin/sh\nholodeck:x:1000:1000:Holodeck User:/workspace:/bin/sh\n",
    )?;
    std::fs::write(etc_dir.join("group"), "root:x:0:\nholodeck:x:1000:\n")?;
    std::fs::write(
        etc_dir.join("machine-id"),
        "00000000000000000000000000000000\n",
    )?;

    let mut cmd = configure_bwrap_cmd(&bwrap, &config, &ws_dir, &etc_dir);
    // Detached GUI windows should outlive the short-lived `isolinear-open` launcher process.
    cmd.kill_on_drop(false);
    let child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            HolodeckError::SandboxExecution(format!("Failed to spawn detached sandbox: {e}"))
        })?;
    Ok(child.id().unwrap_or(0))
}
