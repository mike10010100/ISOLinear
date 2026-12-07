//! Safe Workspace Filesystem Inspection, Nixpkgs Search, and Adaptive OS Pre-Flight Validator (Phase 4).
//!
//! Equips the general-purpose Ship's Computer with read-only workspace inspection (`fs_list`, `fs_read`),
//! live capability discovery (`nix_search`), and real detached-worktree pre-flight verification for
//! self-modifying declarative OS modules (`modules/adaptive/*.nix`).

use crate::error::{Result, SensorError};
use serde_json::{json, Value};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Hard byte ceiling for `fs_read` responses (64 KiB).
pub const MAX_FS_READ_BYTES: usize = 65_536;

/// Lists files and subdirectories inside a validated user workspace path.
pub fn list_workspace_dir(path_str: &str, max_entries: usize) -> Result<Value> {
    let valid_path = isolinear_core::path::validate_workspace_path_str(path_str)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

    if !valid_path.is_dir() {
        return Err(SensorError::InvalidRequest(format!(
            "Path '{}' is not a directory",
            valid_path.display()
        )));
    }

    let cap = max_entries.clamp(1, 200);
    let is_tmp = isolinear_core::path::is_temp_path(&valid_path);
    let read_dir = std::fs::read_dir(&valid_path)?;

    let mut items: Vec<(bool, String, Value)> = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') && !(is_tmp && name.starts_with(".tmp")) {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
        let kind = if entry.file_type().is_ok_and(|ft| ft.is_symlink()) {
            "symlink"
        } else if is_dir {
            "dir"
        } else {
            "file"
        };
        let size_bytes = meta.as_ref().map_or(0, std::fs::Metadata::len);
        let modified_epoch = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());

        items.push((
            !is_dir,
            name.clone(),
            json!({
                "name": name,
                "path": entry.path().to_string_lossy(),
                "kind": kind,
                "size_bytes": size_bytes,
                "modified_epoch": modified_epoch,
            }),
        ));
    }

    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let total_entries = items.len();
    let truncated = total_entries > cap;
    let entries: Vec<Value> = items.into_iter().take(cap).map(|(_, _, v)| v).collect();

    Ok(json!({
        "path": valid_path.to_string_lossy(),
        "total_entries": total_entries,
        "truncated": truncated,
        "entries": entries,
    }))
}

/// Reads bounded UTF-8 text from a validated user workspace file.
pub fn read_workspace_file(path_str: &str, start_line: usize, max_lines: usize) -> Result<Value> {
    let valid_path = isolinear_core::path::validate_workspace_path_str(path_str)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;

    if !valid_path.is_file() {
        return Err(SensorError::InvalidRequest(format!(
            "Path '{}' is not a regular file",
            valid_path.display()
        )));
    }

    let raw_bytes = std::fs::read(&valid_path)?;
    if raw_bytes.iter().take(4096).any(|&b| b == 0) {
        return Err(SensorError::InvalidRequest(format!(
            "File '{}' appears to be binary (contains NUL bytes); use `intent_open_file` to inspect binary payloads",
            valid_path.display()
        )));
    }

    let text = String::from_utf8_lossy(&raw_bytes);
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let start_idx = start_line.saturating_sub(1).min(total_lines);
    let line_cap = max_lines.clamp(1, 500);

    let mut out = String::new();
    let mut lines_returned = 0usize;
    let mut truncated = false;

    for line in all_lines.iter().skip(start_idx).take(line_cap) {
        if out.len().saturating_add(line.len()).saturating_add(1) > MAX_FS_READ_BYTES {
            truncated = true;
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
        lines_returned += 1;
    }

    if start_idx.saturating_add(lines_returned) < total_lines {
        truncated = true;
    }

    Ok(json!({
        "path": valid_path.to_string_lossy(),
        "total_lines": total_lines,
        "start_line": start_idx + 1,
        "lines_returned": lines_returned,
        "truncated": truncated,
        "content": out,
    }))
}

/// Validates a `nix_search` query string against flag injection and shell metacharacters.
pub fn validate_nix_search_query(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(SensorError::InvalidRequest(
            "Search query must be 1..=128 characters".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(SensorError::InvalidRequest(format!(
            "Search query cannot start with '-': '{trimmed}'"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.' | '+' | '/'))
    {
        return Err(SensorError::InvalidRequest(format!(
            "Search query contains forbidden characters: '{trimmed}'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Searches `nixpkgs` via `nix search nixpkgs <query> --json` (bounded and timeout-capped).
pub async fn search_nixpkgs(query: &str, limit: usize) -> Result<Value> {
    let safe_query = validate_nix_search_query(query)?;
    let nix_bin = holodeck::discover_nix()
        .map_err(|e| SensorError::ServiceUnavailable(format!("nix binary unavailable: {e}")))?;

    let mut cmd = tokio::process::Command::new(&nix_bin);
    cmd.args([
        "--extra-experimental-features",
        "nix-command flakes",
        "search",
        "nixpkgs",
        &safe_query,
        "--json",
    ]);

    let output = tokio::time::timeout(std::time::Duration::from_secs(25), cmd.output())
        .await
        .map_err(|_| SensorError::ServiceUnavailable("nix search timed out after 25s".to_string()))?
        .map_err(|e| SensorError::ServiceUnavailable(format!("Failed to run nix search: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(SensorError::ServiceUnavailable(format!(
            "nix search failed (exit {}): {}",
            output.status.code().unwrap_or(-1),
            stderr.trim()
        )));
    }

    let parsed: serde_json::Map<String, Value> = serde_json::from_slice(&output.stdout)?;
    let cap = limit.clamp(1, 25);
    let mut results = Vec::new();

    for (full_attr, meta) in parsed {
        let attr = full_attr
            .splitn(3, '.')
            .nth(2)
            .unwrap_or(&full_attr)
            .to_string();
        let pname = meta
            .get("pname")
            .and_then(Value::as_str)
            .unwrap_or(&attr)
            .to_string();
        let version = meta
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let description = meta
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        results.push(json!({
            "attr": attr,
            "pname": pname,
            "version": version,
            "description": description,
        }));
        if results.len() >= cap {
            break;
        }
    }

    Ok(json!({
        "query": safe_query,
        "count": results.len(),
        "packages": results,
    }))
}

/// Validates an adaptive NixOS module filename (`[a-z0-9][a-z0-9_-]{0,63}.nix`, excluding `default.nix`).
pub fn validate_adaptive_module_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed == "default.nix" {
        return Err(SensorError::InvalidRequest(
            "Cannot overwrite 'default.nix'; provide a distinct adaptive module filename (e.g. 'pkg-libreoffice.nix')".to_string(),
        ));
    }
    let Some(stem) = trimmed.strip_suffix(".nix") else {
        return Err(SensorError::InvalidRequest(format!(
            "Adaptive module name '{raw}' must end with '.nix'"
        )));
    };
    if stem.is_empty() || stem.len() > 64 {
        return Err(SensorError::InvalidRequest(format!(
            "Adaptive module stem '{stem}' must be 1..=64 characters"
        )));
    }
    let mut chars = stem.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return Err(SensorError::InvalidRequest(format!(
            "Adaptive module name '{raw}' must start with an alphanumeric character"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
        return Err(SensorError::InvalidRequest(format!(
            "Adaptive module name '{raw}' may only contain lowercase letters, digits, '-' and '_'"
        )));
    }
    Ok(trimmed)
}

/// Validates a proposed self-modifying NixOS module (`modules/adaptive/<module_name>`)
/// inside a real detached Git worktree of the OS flake without touching the host checkout.
///
/// Steps:
/// 1. Syntax check (`nix-instantiate --parse` if available)
/// 2. Allocate detached `holodeck::EphemeralWorktree` from `flake_dir`
/// 3. Write `modules/adaptive/<module_name>` + `git add` inside the detached worktree
/// 4. Evaluate modified flake (`nix flake check --no-build`)
/// 5. Optionally run dry-build and/or `holodeck::simulate_vm` against the modified worktree
#[allow(clippy::too_many_lines)]
pub async fn validate_adaptive_module(
    flake_dir: &str,
    module_name: &str,
    nix_source: &str,
    run_dry_build: bool,
    run_vm_test: bool,
) -> Result<Value> {
    let valid_flake_dir = isolinear_core::path::validate_workspace_path_str(flake_dir)
        .map_err(|e| SensorError::InvalidRequest(e.to_string()))?;
    if !valid_flake_dir.join("flake.nix").is_file() {
        return Err(SensorError::InvalidRequest(format!(
            "Directory '{}' does not contain a flake.nix",
            valid_flake_dir.display()
        )));
    }
    let safe_name = validate_adaptive_module_name(module_name)?;
    if nix_source.trim().is_empty() || nix_source.len() > MAX_FS_READ_BYTES {
        return Err(SensorError::InvalidRequest(
            "Nix module source must be non-empty and <= 64 KiB".to_string(),
        ));
    }

    let mut diagnostics: Vec<String> = Vec::new();

    // 1. Pre-flight Nix parser syntax check
    let syntax_ok = check_nix_syntax(nix_source, &mut diagnostics).await;

    // 2. Allocate detached Git worktree from the OS flake (host remains pristine)
    let wt_cfg = holodeck::GitWorktreeConfig::new(valid_flake_dir.clone()).with_capture_diff(true);
    let mut wt = holodeck::EphemeralWorktree::create(&wt_cfg)
        .await
        .map_err(|e| {
            SensorError::InvalidRequest(format!("Failed to allocate flake worktree: {e}"))
        })?;

    let rel_path = format!("modules/adaptive/{safe_name}");
    let target_file = wt.path().join(&rel_path);
    if let Some(parent) = target_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&target_file, nix_source)?;

    // Stage the new file inside the detached worktree so Nix flakes include it during evaluation
    if let Ok(git_bin) = holodeck::worktree::find_git_bin() {
        let _ = tokio::process::Command::new(&git_bin)
            .args(["-C", &wt.path().to_string_lossy(), "add", &rel_path])
            .output()
            .await;
    }

    // 3. Evaluate the modified detached flake (`nix flake check --no-build`)
    let mut flake_check_ok = false;
    let mut dry_build_ok: Option<bool> = None;
    let mut vm_test_ok: Option<bool> = None;

    if syntax_ok {
        if let Ok(nix_bin) = holodeck::discover_nix() {
            let wt_ref = format!("path:{}", wt.path().display());
            let chk = tokio::time::timeout(
                std::time::Duration::from_secs(90),
                tokio::process::Command::new(&nix_bin)
                    .args([
                        "--extra-experimental-features",
                        "nix-command flakes",
                        "flake",
                        "check",
                        "--no-build",
                        &wt_ref,
                    ])
                    .output(),
            )
            .await;

            match chk {
                Ok(Ok(out)) if out.status.success() => {
                    flake_check_ok = true;
                    diagnostics.push(
                        "nix flake check --no-build passed on modified worktree.".to_string(),
                    );
                }
                Ok(Ok(out)) => {
                    let err = String::from_utf8_lossy(&out.stderr);
                    diagnostics.push(format!(
                        "nix flake check failed: {}",
                        err.lines().take(12).collect::<Vec<_>>().join(" | ")
                    ));
                }
                Ok(Err(e)) => diagnostics.push(format!("Failed to invoke nix flake check: {e}")),
                Err(_) => diagnostics.push("nix flake check timed out after 90s.".to_string()),
            }

            if flake_check_ok && run_dry_build {
                let target_attr = format!(
                    "path:{}#nixosConfigurations.workstation.config.system.build.toplevel",
                    wt.path().display()
                );
                let db = tokio::time::timeout(
                    std::time::Duration::from_secs(120),
                    tokio::process::Command::new(&nix_bin)
                        .args([
                            "--extra-experimental-features",
                            "nix-command flakes",
                            "build",
                            &target_attr,
                            "--dry-run",
                            "--no-link",
                        ])
                        .output(),
                )
                .await;
                match db {
                    Ok(Ok(out)) if out.status.success() => {
                        dry_build_ok = Some(true);
                        diagnostics.push("workstation toplevel dry-build succeeded.".to_string());
                    }
                    Ok(Ok(out)) => {
                        dry_build_ok = Some(false);
                        let err = String::from_utf8_lossy(&out.stderr);
                        diagnostics.push(format!(
                            "workstation dry-build failed: {}",
                            err.lines().take(10).collect::<Vec<_>>().join(" | ")
                        ));
                    }
                    _ => {
                        dry_build_ok = Some(false);
                        diagnostics.push("workstation dry-build errored or timed out.".to_string());
                    }
                }
            }
        } else {
            diagnostics.push("nix binary unavailable; flake evaluation skipped.".to_string());
        }

        if flake_check_ok && run_vm_test {
            let vm_ref = format!("{}#vm", wt.path().display());
            match holodeck::simulate_vm(holodeck::VmTestConfig {
                flake_ref: vm_ref,
                timeout_secs: 60,
            })
            .await
            {
                Ok(res) => {
                    vm_test_ok = Some(res.passed);
                    diagnostics.push(res.summary);
                }
                Err(e) => {
                    vm_test_ok = Some(false);
                    diagnostics.push(format!("MicroVM simulation error: {e}"));
                }
            }
        }
    }

    let diff = wt.cleanup().await.ok().flatten().unwrap_or_default();
    let ready_to_apply =
        syntax_ok && flake_check_ok && dry_build_ok.unwrap_or(true) && vm_test_ok.unwrap_or(true);

    Ok(json!({
        "module_rel_path": rel_path,
        "syntax_ok": syntax_ok,
        "flake_check_ok": flake_check_ok,
        "dry_build_ok": dry_build_ok,
        "vm_test_ok": vm_test_ok,
        "ready_to_apply": ready_to_apply,
        "diff": diff,
        "diagnostics": diagnostics,
    }))
}

async fn check_nix_syntax(nix_source: &str, diagnostics: &mut Vec<String>) -> bool {
    use tokio::io::AsyncWriteExt;

    let parse_bin = find_binary("nix-instantiate");
    let Some(bin) = parse_bin else {
        diagnostics.push(
            "nix-instantiate not in PATH; deferring syntax check to nix flake check.".to_string(),
        );
        return true;
    };

    let Ok(mut child) = tokio::process::Command::new(bin)
        .args(["--parse", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    else {
        diagnostics.push("Failed to spawn nix-instantiate.".to_string());
        return false;
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(nix_source.as_bytes()).await;
    }

    match child.wait_with_output().await {
        Ok(out) if out.status.success() => {
            diagnostics.push("Nix syntax parse passed.".to_string());
            true
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            diagnostics.push(format!("Nix syntax error: {}", err.trim()));
            false
        }
        Err(e) => {
            diagnostics.push(format!("Failed to run nix-instantiate: {e}"));
            false
        }
    }
}

fn find_binary(name: &str) -> Option<std::path::PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for prefix in [
        "/run/current-system/sw/bin",
        "/nix/var/nix/profiles/default/bin",
    ] {
        let candidate = Path::new(prefix).join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fs_list_and_read_on_temp_workspace(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let sub = tmp.path().join("notes");
        std::fs::create_dir_all(&sub)?;
        let file = sub.join("log.txt");
        std::fs::write(&file, "line 1\nline 2\nline 3\n")?;

        let listing = list_workspace_dir(&sub.to_string_lossy(), 50)?;
        assert_eq!(listing["total_entries"], 1);
        assert_eq!(listing["entries"][0]["name"], "log.txt");

        let read = read_workspace_file(&file.to_string_lossy(), 2, 2)?;
        assert_eq!(read["start_line"], 2);
        assert_eq!(read["lines_returned"], 2);
        assert_eq!(read["content"], "line 2\nline 3");

        // Reject forbidden host paths and binary files
        assert!(list_workspace_dir("/etc", 10).is_err());
        let bin = sub.join("blob.bin");
        std::fs::write(&bin, [0x7F, b'E', b'L', b'F', 0x00, 0x01])?;
        assert!(read_workspace_file(&bin.to_string_lossy(), 1, 10).is_err());
        Ok(())
    }

    #[test]
    fn test_validate_nix_query_and_adaptive_module_names() {
        assert!(validate_nix_search_query("ripgrep").is_ok());
        assert!(validate_nix_search_query("libreoffice qt").is_ok());
        assert!(validate_nix_search_query("-flag").is_err());
        assert!(validate_nix_search_query("foo; rm -rf /").is_err());

        assert!(validate_adaptive_module_name("pkg-libreoffice.nix").is_ok());
        assert!(validate_adaptive_module_name("default.nix").is_err());
        assert!(validate_adaptive_module_name("../escape.nix").is_err());
        assert!(validate_adaptive_module_name("missing_ext").is_err());
    }
}
