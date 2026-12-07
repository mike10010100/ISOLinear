//! Live Ephemeral Environment Synthesis (`holodeck::synth`).
//!
//! Synthesizes declarative Nix expressions (`shell.nix`) from natural-language
//! or structured package requests and executes workloads inside hermetic
//! Bubblewrap (`bwrap`) containers without polluting the host environment.

use crate::error::{HolodeckError, Result};
use crate::sandbox::{
    run_sandbox, validate_workspace_path, ResourceLimits, SandboxConfig, SandboxOutput,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use tracing::{debug, info};

/// Reserved Nix language keywords that cannot be bare attribute identifiers in `with pkgs; [ ... ]`.
const NIX_RESERVED_KEYWORDS: &[&str] = &[
    "assert", "else", "if", "import", "in", "inherit", "let", "or", "rec", "then", "with",
];

/// Configuration for synthesizing and executing an ephemeral Nix environment inside a Holodeck sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthConfig {
    /// Requested Nixpkgs package attribute names (e.g., `["python3", "jq", "ripgrep"]`).
    pub packages: Vec<String>,
    /// Optional command and arguments to run inside the synthesized environment.
    /// If empty, defaults to verifying package availability and printing environment metadata.
    pub command: Vec<String>,
    /// Optional host workspace directory to mount at `/workspace`.
    /// When `None`, a throwaway `tmpfs` workspace is allocated and destroyed on exit.
    pub workspace: Option<PathBuf>,
    /// Whether to persist the synthesized `shell.nix` into `workspace` on the host.
    /// Defaults to `false` to preserve host inviolability until transactional approval.
    pub persist_shell_nix: bool,
    /// Whether to grant outbound network connectivity inside the sandbox (default: `false`).
    pub network: bool,
    /// Maximum execution time in seconds before terminating the sandbox (default: `120`).
    pub timeout_secs: u64,
    /// Optional Nixpkgs flake reference to pin `nix print-dev-env` synthesis (e.g. `nixpkgs` or `github:NixOS/nixpkgs/nixos-unstable`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flake_ref: Option<String>,
    /// Resource and output containment limits enforced on the sandbox.
    #[serde(default)]
    pub limits: ResourceLimits,
}

impl Default for SynthConfig {
    fn default() -> Self {
        Self {
            packages: Vec::new(),
            command: Vec::new(),
            workspace: None,
            persist_shell_nix: false,
            network: false,
            timeout_secs: 120,
            flake_ref: None,
            limits: ResourceLimits::default(),
        }
    }
}

/// Output produced by synthesizing and running an ephemeral Holodeck environment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthResult {
    /// Normalized, validated Nixpkgs package identifiers included in the environment.
    pub packages: Vec<String>,
    /// Declarative `shell.nix` expression synthesized for the requested toolchain.
    pub shell_nix: String,
    /// Reproducible flake-pinned `flake.nix` expression synthesized for the requested toolchain.
    #[serde(default)]
    pub flake_nix: String,
    /// Resolution strategy used (`"nix_print_dev_env"`, `"nix_build"`, or `"local_store_cache"`).
    #[serde(default)]
    pub resolution_method: String,
    /// Resolved `/nix/store/.../bin` or system binary directories provisioned on `PATH`.
    pub resolved_paths: Vec<String>,
    /// Path where `shell.nix` was persisted on the host, if `persist_shell_nix` was enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persisted_path: Option<String>,
    /// Execution result from the hermetic Bubblewrap (`bwrap`) container.
    pub sandbox_output: SandboxOutput,
}

/// Validates that a package identifier is a safe, well-formed Nixpkgs attribute path
/// (e.g., `python3`, `jq`, `ripgrep`, `llvmPackages_18.clang`, `python311Packages.pytest`).
///
/// Rejects shell metacharacters, Nix expression injection (`;`, `{`, `}`, `"`, `'`, `$`, `(`),
/// path traversal (`..`, `/`, `\`), leading dashes/dots, and Nix reserved keywords.
pub fn validate_package_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(HolodeckError::InvalidConfig(
            "Package name cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > 128 {
        return Err(HolodeckError::InvalidConfig(format!(
            "Package name '{trimmed}' exceeds maximum length of 128 characters"
        )));
    }
    if trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        return Err(HolodeckError::SecurityViolation(format!(
            "Package name '{trimmed}' contains forbidden path traversal characters"
        )));
    }

    for segment in trimmed.split('.') {
        if segment.is_empty() {
            return Err(HolodeckError::InvalidConfig(format!(
                "Package name '{trimmed}' contains an empty attribute segment"
            )));
        }
        let first = segment.chars().next().unwrap_or('_');
        if !first.is_ascii_alphabetic() && first != '_' {
            return Err(HolodeckError::InvalidConfig(format!(
                "Package segment '{segment}' in '{trimmed}' must start with an ASCII letter or underscore"
            )));
        }
        if NIX_RESERVED_KEYWORDS.contains(&segment) {
            return Err(HolodeckError::InvalidConfig(format!(
                "Package segment '{segment}' in '{trimmed}' is a reserved Nix keyword"
            )));
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
        {
            return Err(HolodeckError::SecurityViolation(format!(
                "Package name '{trimmed}' contains forbidden characters outside [a-zA-Z0-9_+-]"
            )));
        }
    }

    Ok(normalize_nixpkgs_alias(trimmed).to_string())
}

/// Maps common CLI binary shorthand names to their canonical `<nixpkgs>` attribute names.
#[must_use]
pub fn normalize_nixpkgs_alias(pkg: &str) -> &str {
    match pkg {
        "rg" => "ripgrep",
        "nvim" => "neovim",
        "node" => "nodejs",
        "python" => "python3",
        other => other,
    }
}

/// Maps a `<nixpkgs>` package name to its primary executable binary name for `PATH` discovery.
#[must_use]
pub fn canonical_binary_for_package(pkg: &str) -> &str {
    let leaf = pkg.rsplit('.').next().unwrap_or(pkg);
    match leaf {
        "ripgrep" => "rg",
        "neovim" => "nvim",
        "nodejs" => "node",
        "gnugrep" => "grep",
        "gnused" => "sed",
        "findutils" => "find",
        "diffutils" => "diff",
        "coreutils" => "env",
        "iproute2" => "ip",
        "openssh" => "ssh",
        other => other,
    }
}

/// Synthesizes a reproducible, declarative `shell.nix` expression for the given packages.
///
/// Validates and deduplicates all package names in deterministic order before rendering.
pub fn synthesize_shell_nix(packages: &[String]) -> Result<(Vec<String>, String)> {
    if packages.is_empty() {
        return Err(HolodeckError::InvalidConfig(
            "At least one package must be specified to synthesize a Holodeck environment"
                .to_string(),
        ));
    }

    let mut normalized = Vec::with_capacity(packages.len());
    for pkg in packages {
        let valid = validate_package_name(pkg)?;
        if !normalized.contains(&valid) {
            normalized.push(valid);
        }
    }

    let pkg_lines = normalized
        .iter()
        .map(|p| format!("    {p}"))
        .collect::<Vec<_>>()
        .join("\n");

    let shell_nix = format!(
        "# Synthesized by ISOLinear Holodeck Environment Engine\n\
         {{ pkgs ? import <nixpkgs> {{}} }}:\n\n\
         pkgs.mkShell {{\n  \
           name = \"isolinear-ephemeral-holodeck\";\n  \
           buildInputs = with pkgs; [\n\
         {pkg_lines}\n  \
           ];\n\
         }}\n"
    );

    Ok((normalized, shell_nix))
}

/// Validates a nixpkgs flake input reference used by flake-pinned synthesis.
pub fn validate_nixpkgs_flake_ref(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(HolodeckError::InvalidConfig(
            "Flake reference must be 1..=256 characters".to_string(),
        ));
    }
    if trimmed.starts_with('-')
        || trimmed.contains('"')
        || trimmed.contains('\'')
        || trimmed.contains(';')
        || trimmed.contains('$')
        || trimmed.contains('`')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return Err(HolodeckError::SecurityViolation(format!(
            "Flake reference '{trimmed}' contains forbidden characters"
        )));
    }
    Ok(trimmed.to_string())
}

/// Synthesizes a reproducible flake-pinned `flake.nix` devShell for the requested packages.
pub fn synthesize_flake_nix(packages: &[String], nixpkgs_ref: &str) -> Result<String> {
    let safe_ref = validate_nixpkgs_flake_ref(nixpkgs_ref)?;
    let (normalized, _) = synthesize_shell_nix(packages)?;
    let pkg_lines = normalized
        .iter()
        .map(|p| format!("          {p}"))
        .collect::<Vec<_>>()
        .join("\n");
    let system = current_nix_system();

    Ok(format!(
        "# Synthesized by ISOLinear Holodeck Environment Engine\n\
         {{\n\
           description = \"ISOLinear ephemeral Holodeck devShell\";\n\
           inputs.nixpkgs.url = \"{safe_ref}\";\n\
           outputs = {{ self, nixpkgs }}: let\n\
             pkgs = import nixpkgs {{ system = \"{system}\"; }};\n\
           in {{\n\
             devShells.\"{system}\".default = pkgs.mkShell {{\n\
               name = \"isolinear-ephemeral-holodeck\";\n\
               packages = with pkgs; [\n\
         {pkg_lines}\n\
               ];\n\
             }};\n\
           }};\n\
         }}\n"
    ))
}

fn current_nix_system() -> &'static str {
    match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "linux") => "aarch64-linux",
        _ => "x86_64-linux",
    }
}

/// Resolves package binary directories using real flake-pinned `nix print-dev-env --json`.
async fn resolve_via_nix_print_dev_env(flake_nix: &str, network: bool) -> Option<Vec<String>> {
    let nix_bin = crate::simulation::discover_nix().ok()?;
    let staging = tempfile::Builder::new()
        .prefix("holodeck-flake-")
        .tempdir()
        .ok()?;
    std::fs::write(staging.path().join("flake.nix"), flake_nix).ok()?;

    let target = format!("path:{}", staging.path().display());
    let mut cmd = tokio::process::Command::new(&nix_bin);
    cmd.args([
        "--extra-experimental-features",
        "nix-command flakes",
        "print-dev-env",
        "--json",
        "--no-write-lock-file",
    ]);
    if !network {
        cmd.arg("--offline");
    }
    cmd.arg(&target);

    let output = tokio::time::timeout(std::time::Duration::from_secs(45), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let path_val = parsed
        .get("variables")
        .and_then(|v| v.get("PATH"))
        .and_then(|p| p.get("value"))
        .and_then(serde_json::Value::as_str)?;

    let mut dirs = Vec::new();
    for entry in std::env::split_paths(path_val) {
        if entry.is_dir() && is_hermetic_store_or_system_bin_dir(&entry) {
            let s = entry.to_string_lossy().to_string();
            if !dirs.contains(&s) {
                dirs.push(s);
            }
        }
    }
    if dirs.is_empty() {
        None
    } else {
        Some(dirs)
    }
}

/// Resolves `/nix/store/.../bin` or system binary directories that provide the requested packages.
///
/// Inspects the current host `PATH` first (instantaneous lookup for packages already present in
fn is_hermetic_store_or_system_bin_dir(dir: &Path) -> bool {
    let s = dir.to_string_lossy();
    (s.starts_with("/nix/store/")
        || s.starts_with("/run/current-system/sw/")
        || s.starts_with("/nix/var/nix/profiles/")
        || s == "/usr/bin"
        || s == "/bin")
        && !s.contains("/.")
}

/// Resolves `/nix/store/.../bin` or system binary directories that provide the requested packages.
///
/// Inspects hermetic entries in the host `PATH` first (instantaneous lookup for packages already
/// present in `/nix/store` or the system profile, excluding personal `/home` shims) and falls back
/// to scanning `/nix/store` for matching `<hash>-<pkg>-*/bin` directories.
#[must_use]
pub fn resolve_package_bin_dirs(packages: &[String]) -> Vec<String> {
    let mut resolved: Vec<String> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();

    let path_dirs: Vec<PathBuf> = std::env::var("PATH")
        .ok()
        .map_or_default(|p| std::env::split_paths(&p).collect());

    for pkg in packages {
        let bin_name = canonical_binary_for_package(pkg);
        let pkg_leaf = pkg.rsplit('.').next().unwrap_or(pkg);
        let mut found_for_pkg = false;

        for dir in &path_dirs {
            if !is_hermetic_store_or_system_bin_dir(dir) {
                continue;
            }
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                if let Ok(canon) = std::fs::canonicalize(&candidate) {
                    if let Some(parent) = canon.parent() {
                        if is_hermetic_store_or_system_bin_dir(parent) {
                            let parent_str = parent.to_string_lossy().to_string();
                            if !resolved.contains(&parent_str) {
                                resolved.push(parent_str);
                            }
                        }
                    }
                }
                let dir_str = dir.to_string_lossy().to_string();
                if !resolved.contains(&dir_str) {
                    resolved.push(dir_str);
                }
                found_for_pkg = true;
                break;
            }
        }

        if !found_for_pkg {
            unresolved.push(pkg_leaf.to_string());
        }
    }

    if !unresolved.is_empty() {
        let store_path = Path::new("/nix/store");
        if let Ok(entries) = std::fs::read_dir(store_path) {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                let name_str = file_name.to_string_lossy();
                // Nix store entries begin with a 32-char base32 hash followed by '-'
                if let Some(rest) = name_str.get(33..) {
                    for pkg_leaf in &unresolved {
                        if (rest == pkg_leaf.as_str()
                            || rest
                                .strip_prefix(pkg_leaf.as_str())
                                .is_some_and(|suffix| suffix.starts_with('-')))
                            && !std::path::Path::new(rest)
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("drv"))
                        {
                            let bin_dir = entry.path().join("bin");
                            if bin_dir.is_dir() {
                                let bin_str = bin_dir.to_string_lossy().to_string();
                                if !resolved.contains(&bin_str) {
                                    resolved.push(bin_str);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    resolved
}

/// Builds the default verification command when no explicit command is supplied to `SynthConfig`.
///
/// Fails closed (exits non-zero) if any requested package binary could not be resolved into
/// the synthesized sandbox environment.
fn default_verification_command(packages: &[String]) -> Vec<String> {
    let mut script_parts = vec![
        "printf '=== ISOLinear Ephemeral Holodeck ===\\n'".to_string(),
        "printf 'Packages: %s\\n' \"$ISOLINEAR_HOLODECK_PACKAGES\"".to_string(),
        "missing=0".to_string(),
    ];

    for pkg in packages {
        let bin = canonical_binary_for_package(pkg);
        script_parts.push(format!(
            "if command -v {bin} >/dev/null 2>&1; then printf '  [OK] {pkg} (%s) -> %s\\n' '{bin}' \"$(command -v {bin})\"; else printf '  [MISSING] {pkg} (%s) not available in local Nix store\\n' '{bin}' >&2; missing=1; fi"
        ));
    }
    script_parts.push("exit \"$missing\"".to_string());

    vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        script_parts.join("; "),
    ]
}

/// Resolves any still-missing packages using `nix build --no-link --print-out-paths`
/// when outbound network mode is explicitly enabled.
async fn resolve_missing_via_nix_build(packages: &[String], resolved: &mut Vec<String>) {
    let Ok(nix_bin) = crate::simulation::discover_nix() else {
        return;
    };

    for pkg in packages {
        let bin_name = canonical_binary_for_package(pkg);
        let already_found = resolved
            .iter()
            .any(|dir| Path::new(dir).join(bin_name).is_file());
        if already_found {
            continue;
        }

        let attr = format!("nixpkgs#{pkg}");
        let out = tokio::process::Command::new(&nix_bin)
            .args(["build", &attr, "--no-link", "--print-out-paths"])
            .output()
            .await;

        if let Ok(output) = out {
            if output.status.success() {
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    let bin_dir = PathBuf::from(line.trim()).join("bin");
                    if bin_dir.is_dir() && is_hermetic_store_or_system_bin_dir(&bin_dir) {
                        let s = bin_dir.to_string_lossy().to_string();
                        if !resolved.contains(&s) {
                            resolved.push(s);
                        }
                    }
                }
            }
        }
    }
}

/// Synthesizes a declarative `shell.nix` and flake-pinned `flake.nix` environment and executes
/// the requested command inside an isolated Bubblewrap (`bwrap`) container.
pub async fn run_synthesized_sandbox(config: SynthConfig) -> Result<SynthResult> {
    let (normalized_packages, shell_nix) = synthesize_shell_nix(&config.packages)?;
    let nixpkgs_ref = config
        .flake_ref
        .clone()
        .or_else(|| std::env::var("ISOLINEAR_NIXPKGS_REF").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "nixpkgs".to_string());
    let flake_nix = synthesize_flake_nix(&normalized_packages, &nixpkgs_ref)?;

    // 1. Try real flake-pinned `nix print-dev-env --json` resolution first when requested or online
    let mut resolution_method = "local_store_cache".to_string();
    let mut resolved_paths = if config.network || config.flake_ref.is_some() {
        resolve_via_nix_print_dev_env(&flake_nix, config.network)
            .await
            .map_or_else(Vec::new, |dev_env_dirs| {
                resolution_method = "nix_print_dev_env".to_string();
                dev_env_dirs
            })
    } else {
        Vec::new()
    };

    // 2. Supplement from hermetic local Nix store / system PATH cache
    for dir in resolve_package_bin_dirs(&normalized_packages) {
        if !resolved_paths.contains(&dir) {
            resolved_paths.push(dir);
        }
    }

    // 3. If still missing packages and network is enabled, resolve via `nix build`
    if config.network {
        let before = resolved_paths.len();
        resolve_missing_via_nix_build(&normalized_packages, &mut resolved_paths).await;
        if resolved_paths.len() > before && resolution_method == "local_store_cache" {
            resolution_method = "nix_build".to_string();
        }
    }

    // Prepare workspace or temporary staging directory for shell.nix
    let (workspace_for_sandbox, persisted_path, _ephemeral_guard, ro_binds) =
        prepare_synth_workspace(
            config.workspace.as_ref(),
            config.persist_shell_nix,
            &shell_nix,
        )?;

    let mut env = HashMap::new();
    let mut path_entries = resolved_paths.clone();
    for fallback in ["/bin", "/usr/bin", "/run/current-system/sw/bin"] {
        if !path_entries.iter().any(|p| p == fallback) {
            path_entries.push(fallback.to_string());
        }
    }
    env.insert("PATH".to_string(), path_entries.join(":"));
    env.insert("IN_NIX_SHELL".to_string(), "impure".to_string());
    env.insert(
        "ISOLINEAR_HOLODECK_PACKAGES".to_string(),
        normalized_packages.join(","),
    );

    let command = if config.command.is_empty() {
        default_verification_command(&normalized_packages)
    } else {
        config.command
    };

    info!(
        packages = ?normalized_packages,
        resolved_count = resolved_paths.len(),
        method = %resolution_method,
        persist = config.persist_shell_nix,
        "Executing synthesized Holodeck environment"
    );
    debug!("Synthesized shell.nix:\n{}", shell_nix);

    let sandbox_cfg = SandboxConfig {
        workspace: workspace_for_sandbox,
        worktree: None,
        network: config.network,
        allow_wayland: false,
        env,
        ro_binds,
        rw_binds: Vec::new(),
        command,
        timeout_secs: config.timeout_secs,
        limits: config.limits,
    };

    let sandbox_output = run_sandbox(sandbox_cfg).await?;

    Ok(SynthResult {
        packages: normalized_packages,
        shell_nix,
        flake_nix,
        resolution_method,
        resolved_paths,
        persisted_path,
        sandbox_output,
    })
}

#[allow(clippy::type_complexity)]
fn prepare_synth_workspace(
    workspace: Option<&PathBuf>,
    persist_shell_nix: bool,
    shell_nix: &str,
) -> Result<(
    Option<PathBuf>,
    Option<String>,
    Option<TempDir>,
    Vec<(PathBuf, PathBuf)>,
)> {
    if let Some(ws) = workspace {
        let validated = validate_workspace_path(ws)?;
        if !validated.exists() {
            std::fs::create_dir_all(&validated)?;
        }

        if persist_shell_nix {
            let shell_nix_path = validated.join("shell.nix");
            std::fs::write(&shell_nix_path, shell_nix)?;
            Ok((
                Some(validated),
                Some(shell_nix_path.to_string_lossy().to_string()),
                None,
                Vec::new(),
            ))
        } else {
            // Host inviolability: do not write unapproved files into the host workspace!
            // Mount the synthesized shell.nix read-only at /tmp/holodeck-shell.nix instead.
            let staging = tempfile::Builder::new()
                .prefix("holodeck-synth-")
                .tempdir()?;
            let staged_file = staging.path().join("shell.nix");
            std::fs::write(&staged_file, shell_nix)?;
            let ro_binds = vec![(staged_file, PathBuf::from("/tmp/holodeck-shell.nix"))];
            Ok((Some(validated), None, Some(staging), ro_binds))
        }
    } else {
        // Allocate an ephemeral workspace that is automatically deleted on drop,
        // and materialize `/workspace/shell.nix` inside it so commands can inspect it directly.
        let temp_ws = tempfile::Builder::new()
            .prefix("holodeck-synth-ws-")
            .tempdir()?;
        let shell_nix_path = temp_ws.path().join("shell.nix");
        std::fs::write(&shell_nix_path, shell_nix)?;
        let ws_path = temp_ws.path().to_path_buf();
        Ok((Some(ws_path), None, Some(temp_ws), Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_package_name_accepts_valid_identifiers() {
        assert_eq!(
            validate_package_name("python3").ok().as_deref(),
            Some("python3")
        );
        assert_eq!(validate_package_name("jq").ok().as_deref(), Some("jq"));
        assert_eq!(
            validate_package_name("  rg  ").ok().as_deref(),
            Some("ripgrep")
        );
        assert_eq!(
            validate_package_name("llvmPackages_18.clang")
                .ok()
                .as_deref(),
            Some("llvmPackages_18.clang")
        );
        assert_eq!(
            validate_package_name("gcc-unwrapped").ok().as_deref(),
            Some("gcc-unwrapped")
        );
        assert_eq!(
            validate_package_name("libstdc++5").ok().as_deref(),
            Some("libstdc++5")
        );
    }

    #[test]
    fn test_validate_package_name_rejects_injections_and_traversal() {
        let invalid_inputs = [
            "",
            "   ",
            "../etc/passwd",
            "pkgs/jq",
            "jq; rm -rf /",
            "jq ]; shellHook = \"id\"; x = [",
            "$(whoami)",
            "`id`",
            "-flag-injection",
            ".hidden",
            "python3..pip",
            "with",
            "import",
            "let",
        ];

        for input in invalid_inputs {
            assert!(
                validate_package_name(input).is_err(),
                "Expected package validation to reject adversarial input: {input}"
            );
        }
    }

    #[test]
    fn test_synthesize_shell_nix_deduplicates_and_formats() {
        let packages = vec![
            "python3".to_string(),
            "jq".to_string(),
            "rg".to_string(),
            "jq".to_string(),
        ];
        let res = synthesize_shell_nix(&packages);
        assert!(res.is_ok());
        if let Ok((normalized, nix_expr)) = res {
            assert_eq!(normalized, vec!["python3", "jq", "ripgrep"]);
            assert!(nix_expr.contains("pkgs.mkShell {"));
            assert!(nix_expr.contains("buildInputs = with pkgs; ["));
            assert!(nix_expr.contains("    python3\n    jq\n    ripgrep"));
        }
    }

    #[test]
    fn test_synthesize_shell_nix_rejects_empty_package_list() {
        let empty: Vec<String> = Vec::new();
        assert!(synthesize_shell_nix(&empty).is_err());
    }

    #[test]
    fn test_default_verification_command_fails_closed_on_missing_package() {
        let cmd = default_verification_command(&["totallyNonexistentNixPkg999".to_string()]);
        assert_eq!(cmd.len(), 3);
        let script = &cmd[2];
        assert!(script.contains("[MISSING]"));
        assert!(script.contains("exit \"$missing\""));

        let out = std::process::Command::new(&cmd[0]).args(&cmd[1..]).output();
        assert!(out.is_ok(), "failed to run verification shell snippet");
        if let Ok(output) = out {
            assert!(
                !output.status.success(),
                "verification command must exit non-zero for missing packages"
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("[MISSING]"),
                "expected [MISSING] in verification stderr, got: {stderr}"
            );
        }
    }
}
