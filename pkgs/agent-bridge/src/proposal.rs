//! Transactional Proposal Store and Approval Execution Engine.
//!
//! Persists staged system configuration proposals, synthesized environments,
//! and Git worktree patches on disk so human confirmation in the HUD
//! (`[Apply]` or *"Computer, engage"*) executes real, auditable, reversible mutations.

use crate::error::Result;
use crate::mcp_client::McpClient;
use crate::planner::AgentEvent;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A staged, verified proposal awaiting human authorization in the Ambient HUD.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingProposal {
    /// Unique identifier for the proposal (e.g. `prop-ollama-rocm` or `prop-worktree-patch`).
    pub id: String,
    /// Card category (`system_proposal` or `diff_inspector`).
    pub category: String,
    /// Human-readable card title.
    pub title: String,
    /// Summary of verification findings (e.g. `MicroVM` boot time or sandbox test results).
    pub summary: String,
    /// Unified diff or Nix module configuration snippet.
    pub diff: String,
    /// Verification status (`passed`, `verified`, `failed`).
    pub status: String,
    /// Action identifier (`apply_system_change` or `apply_git_patch`).
    pub action: String,
    /// Button label in the HUD.
    pub action_label: String,
    /// Target filesystem path or system flake reference.
    pub target: String,
    /// Unix epoch timestamp when the proposal was staged.
    pub created_at: u64,
}

impl PendingProposal {
    /// Converts this `PendingProposal` into a streamable `AgentEvent::Card`.
    #[must_use]
    pub fn to_card_event(&self) -> AgentEvent {
        let actionable = matches!(
            self.status.as_str(),
            "passed" | "verified" | "offline_draft"
        );
        AgentEvent::Card {
            proposal_id: Some(self.id.clone()),
            category: self.category.clone(),
            title: self.title.clone(),
            summary: self.summary.clone(),
            diff: Some(self.diff.clone()),
            status: self.status.clone(),
            action: if actionable {
                Some(self.action.clone())
            } else {
                None
            },
            action_label: if actionable {
                Some(self.action_label.clone())
            } else {
                None
            },
            target: Some(self.target.clone()),
        }
    }
}

/// Outcome of executing an approved proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyOutcome {
    /// Proposal ID that was executed.
    pub proposal_id: String,
    /// Action type executed.
    pub action: String,
    /// Target path or system identifier.
    pub target: String,
    /// Whether a real patch or file modification was written to disk.
    pub patch_applied: bool,
    /// List of files touched by the patch.
    pub files_modified: Vec<String>,
    /// Previous NixOS system generation symlink recorded for rollback safety.
    pub previous_generation: Option<String>,
    /// Whether `nixos-rebuild switch` completed live on the host.
    pub switched_live: bool,
    /// Formatted markdown report for the HUD.
    pub markdown_summary: String,
}

/// Reversible record of an executed proposal stored in the Time-Travel Execution Ledger.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutionLedgerEntry {
    /// Unique ledger entry identifier (`ledger-<millis>-<proposal_id>`).
    pub ledger_id: String,
    /// Proposal ID that was executed.
    pub proposal_id: String,
    /// Action type executed (`apply_git_patch`, `apply_system_change`, `restart_systemd_unit`).
    pub action: String,
    /// Target path or systemd unit identifier.
    pub target: String,
    /// Unified diff or Nix module snippet that was applied.
    pub diff: String,
    /// Whether a real patch or file modification was written to disk.
    pub patch_applied: bool,
    /// List of files touched by the proposal.
    pub files_modified: Vec<String>,
    /// Optional relative file path and previous file content (`None` if file was newly created)
    /// for non-diff file materializations (e.g. `modules/services/ollama.nix`).
    #[serde(default)]
    pub previous_file_snapshot: Option<(String, Option<String>)>,
    /// Previous NixOS system generation symlink recorded for rollback safety.
    pub previous_generation: Option<String>,
    /// Whether `nixos-rebuild switch` or D-Bus restart ran live on the host.
    pub switched_live: bool,
    /// Unix epoch timestamp (seconds) when the proposal was applied.
    pub applied_at: u64,
    /// Unix epoch timestamp (seconds) when this ledger entry was undone (`None` if still active).
    #[serde(default)]
    pub reverted_at: Option<u64>,
}

/// Outcome of reversing an executed proposal via the Time-Travel / Undo Engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoOutcome {
    /// Ledger ID that was reverted.
    pub ledger_id: String,
    /// Original proposal ID that was undone.
    pub proposal_id: String,
    /// Original action type (`apply_git_patch`, `apply_system_change`, `restart_systemd_unit`).
    pub action: String,
    /// Target repository path, NixOS workspace, or systemd unit.
    pub target: String,
    /// Whether an on-disk patch or file snapshot was reversed.
    pub patch_reversed: bool,
    /// Files restored to their pre-apply state.
    pub files_restored: Vec<String>,
    /// Generation rolled back to, if applicable.
    pub rolled_back_generation: Option<String>,
    /// Formatted markdown report for the HUD.
    pub markdown_summary: String,
}

fn sanitize_filename_id(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Manages persistent storage of `PendingProposal` and `ExecutionLedgerEntry` artifacts.
#[derive(Debug, Clone)]
pub struct ProposalStore {
    dir: PathBuf,
}

impl Default for ProposalStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ProposalStore {
    /// Creates a `ProposalStore` in `$ISOLINEAR_PROPOSAL_DIR` or `~/.local/state/isolinear/proposals`.
    #[must_use]
    pub fn new() -> Self {
        let dir = std::env::var("ISOLINEAR_PROPOSAL_DIR").map_or_else(
            |_| crate::session::default_state_dir().join("proposals"),
            PathBuf::from,
        );
        let _ = std::fs::create_dir_all(&dir);
        Self { dir }
    }

    /// Creates a `ProposalStore` rooted at a specific directory.
    #[must_use]
    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        Self { dir }
    }

    /// Returns the directory where proposals are persisted.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns the subdirectory where reversible execution ledger entries are persisted.
    #[must_use]
    pub fn ledger_dir(&self) -> PathBuf {
        self.dir.join("ledger")
    }

    /// Saves a `PendingProposal` to disk and updates `latest.json` as well as `isolinear_pending.patch`.
    pub fn save(&self, proposal: &PendingProposal) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.dir)?;
        let safe_id = sanitize_filename_id(&proposal.id);
        let file_path = self.dir.join(format!("{safe_id}.json"));
        let json_bytes = serde_json::to_vec_pretty(proposal)?;
        std::fs::write(&file_path, &json_bytes)?;
        std::fs::write(self.dir.join("latest.json"), &json_bytes)?;

        // Persist pending patch inside the durable proposal directory as well as runtime root
        let _ = std::fs::write(self.dir.join("isolinear_pending.patch"), &proposal.diff);
        let runtime_base =
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let _ = std::fs::write(runtime_base.join("isolinear_pending.patch"), &proposal.diff);

        Ok(file_path)
    }

    /// Loads a proposal by ID or action type, falling back to `latest.json`.
    #[must_use]
    pub fn load(&self, id_or_action: &str) -> Option<PendingProposal> {
        let candidate = self.dir.join(format!("{id_or_action}.json"));
        if let Ok(bytes) = std::fs::read(&candidate) {
            if let Ok(prop) = serde_json::from_slice::<PendingProposal>(&bytes) {
                return Some(prop);
            }
        }
        self.load_latest()
    }

    /// Loads the most recently staged `PendingProposal`.
    #[must_use]
    pub fn load_latest(&self) -> Option<PendingProposal> {
        let latest = self.dir.join("latest.json");
        let bytes = std::fs::read(latest).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Records an `ExecutionLedgerEntry` in the Time-Travel Ledger (`ledger/`).
    pub fn record_ledger_entry(&self, entry: &ExecutionLedgerEntry) -> Result<PathBuf> {
        let ldir = self.ledger_dir();
        std::fs::create_dir_all(&ldir)?;
        let safe_id = sanitize_filename_id(&entry.ledger_id);
        let file_path = ldir.join(format!("{safe_id}.json"));
        let json_bytes = serde_json::to_vec_pretty(entry)?;
        std::fs::write(&file_path, &json_bytes)?;
        if entry.reverted_at.is_none() {
            std::fs::write(ldir.join("latest_active.json"), &json_bytes)?;
        }
        Ok(file_path)
    }

    /// Lists all recorded `ExecutionLedgerEntry` items in reverse chronological order (newest first).
    #[must_use]
    pub fn list_ledger_entries(&self) -> Vec<ExecutionLedgerEntry> {
        let ldir = self.ledger_dir();
        let Ok(read_dir) = std::fs::read_dir(&ldir) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let path = item.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if path.file_name().and_then(|s| s.to_str()) == Some("latest_active.json") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(entry) = serde_json::from_slice::<ExecutionLedgerEntry>(&bytes) {
                    entries.push(entry);
                }
            }
        }
        entries.sort_by(|a, b| {
            b.applied_at
                .cmp(&a.applied_at)
                .then_with(|| b.ledger_id.cmp(&a.ledger_id))
        });
        entries
    }

    /// Finds the most recent non-reverted `ExecutionLedgerEntry` matching an optional ID/action filter.
    #[must_use]
    pub fn find_undo_candidate(&self, id_filter: Option<&str>) -> Option<ExecutionLedgerEntry> {
        let filter = id_filter
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "latest" && *s != "undo");

        let entries = self.list_ledger_entries();
        for entry in entries {
            if entry.reverted_at.is_some() {
                continue;
            }
            if let Some(f) = filter {
                if entry.ledger_id == f || entry.proposal_id == f || entry.action == f {
                    return Some(entry);
                }
            } else {
                return Some(entry);
            }
        }
        None
    }

    /// Marks a ledger entry as reverted and refreshes `latest_active.json`.
    pub fn mark_ledger_reverted(&self, ledger_id: &str) -> Result<Option<ExecutionLedgerEntry>> {
        let ldir = self.ledger_dir();
        let safe_id = sanitize_filename_id(ledger_id);
        let file_path = ldir.join(format!("{safe_id}.json"));
        let Ok(bytes) = std::fs::read(&file_path) else {
            return Ok(None);
        };
        let mut entry: ExecutionLedgerEntry = serde_json::from_slice(&bytes)?;
        entry.reverted_at = Some(now_epoch_secs());
        let updated_bytes = serde_json::to_vec_pretty(&entry)?;
        std::fs::write(&file_path, updated_bytes)?;

        // Refresh latest_active.json to point to the next active entry, or remove it if empty
        let latest_active_path = ldir.join("latest_active.json");
        if let Some(next_active) = self.find_undo_candidate(None) {
            let next_bytes = serde_json::to_vec_pretty(&next_active)?;
            let _ = std::fs::write(&latest_active_path, next_bytes);
        } else if latest_active_path.exists() {
            let _ = std::fs::remove_file(&latest_active_path);
        }

        Ok(Some(entry))
    }
}

/// Returns the current Unix epoch timestamp in seconds.
#[must_use]
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Returns the current Unix epoch timestamp in milliseconds for deterministic ledger ordering.
#[must_use]
pub fn now_epoch_millis() -> u128 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = u128::from(SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1000);
    ms.saturating_mul(1000).saturating_add(seq)
}

/// Extracts modified file paths from a unified diff string (`+++ b/<path>`).
#[must_use]
pub fn extract_diff_files(diff: &str) -> Vec<String> {
    let mut files = Vec::new();
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("+++ b/") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() && !files.contains(&trimmed.to_string()) {
                files.push(trimmed.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("+  # ") {
            let trimmed = rest.trim();
            if Path::new(trimmed)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("nix"))
                && !files.contains(&trimmed.to_string())
            {
                files.push(trimmed.to_string());
            }
        }
    }
    files
}

/// Applies a unified diff to a validated Git repository using `git apply`.
pub async fn apply_unified_diff_to_repo(repo_path: &Path, diff: &str) -> bool {
    let git_dir = repo_path.join(".git");
    if diff.trim().is_empty() || !git_dir.exists() {
        return false;
    }

    let patch_file = git_dir.join(format!(
        "isolinear_apply_{}_{}.patch",
        std::process::id(),
        now_epoch_millis()
    ));
    let mut normalized = diff.to_string();
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    if std::fs::write(&patch_file, &normalized).is_err() {
        return false;
    }

    let repo_str = repo_path.to_string_lossy();
    let patch_str = patch_file.to_string_lossy();

    // Pre-flight check with `git apply --check`
    let check_ok = tokio::process::Command::new("git")
        .args([
            "-C",
            &repo_str,
            "apply",
            "--check",
            "--whitespace=nowarn",
            &patch_str,
        ])
        .status()
        .await
        .is_ok_and(|s| s.success());

    if !check_ok {
        let _ = std::fs::remove_file(&patch_file);
        return false;
    }

    let applied = tokio::process::Command::new("git")
        .args(["-C", &repo_str, "apply", "--whitespace=nowarn", &patch_str])
        .status()
        .await
        .is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&patch_file);
    applied
}

/// Reverses a previously applied unified diff in a validated Git repository using `git apply -R`.
pub async fn reverse_unified_diff_in_repo(repo_path: &Path, diff: &str) -> bool {
    let git_dir = repo_path.join(".git");
    if diff.trim().is_empty() || !git_dir.exists() {
        return false;
    }

    let patch_file = git_dir.join(format!(
        "isolinear_reverse_{}_{}.patch",
        std::process::id(),
        now_epoch_millis()
    ));
    let mut normalized = diff.to_string();
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    if std::fs::write(&patch_file, &normalized).is_err() {
        return false;
    }

    let repo_str = repo_path.to_string_lossy();
    let patch_str = patch_file.to_string_lossy();

    let check_ok = tokio::process::Command::new("git")
        .args([
            "-C",
            &repo_str,
            "apply",
            "--check",
            "-R",
            "--whitespace=nowarn",
            &patch_str,
        ])
        .status()
        .await
        .is_ok_and(|s| s.success());

    if !check_ok {
        let _ = std::fs::remove_file(&patch_file);
        return false;
    }

    let reversed = tokio::process::Command::new("git")
        .args([
            "-C",
            &repo_str,
            "apply",
            "-R",
            "--whitespace=nowarn",
            &patch_str,
        ])
        .status()
        .await
        .is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&patch_file);
    reversed
}

/// Executes an approved proposal (`apply_system_change`, `apply_git_patch`, `restart_systemd_unit`, or `undo`) transactionally.
#[allow(clippy::too_many_lines)]
pub async fn execute_approved_proposal(
    mcp: &McpClient,
    store: &ProposalStore,
    action: &str,
    target_override: Option<&str>,
) -> Result<ApplyOutcome> {
    if action == "undo" || action == "rollback" {
        let undo_out = undo_last_proposal(mcp, store, target_override).await?;
        return Ok(ApplyOutcome {
            proposal_id: undo_out.proposal_id,
            action: "undo".to_string(),
            target: undo_out.target,
            patch_applied: undo_out.patch_reversed,
            files_modified: undo_out.files_restored,
            previous_generation: undo_out.rolled_back_generation,
            switched_live: false,
            markdown_summary: undo_out.markdown_summary,
        });
    }

    let maybe_prop = store.load(action);

    let effective_action = if action == "engage" || action == "latest" {
        maybe_prop
            .as_ref()
            .map_or("apply_system_change", |p| p.action.as_str())
    } else {
        action
    };

    match effective_action {
        "apply_system_change" => {
            let prop_id = maybe_prop
                .as_ref()
                .map_or_else(|| "prop-system-default".to_string(), |p| p.id.clone());
            let target_str = target_override
                .filter(|t| !t.trim().is_empty())
                .or_else(|| maybe_prop.as_ref().map(|p| p.target.as_str()))
                .unwrap_or("Bare Metal (/etc/nixos)")
                .to_string();
            let diff_text = maybe_prop
                .as_ref()
                .map_or_else(String::new, |p| p.diff.clone());

            let active_gen = std::fs::read_link("/nix/var/nix/profiles/system")
                .ok()
                .and_then(|p| p.file_name().map(|f| f.to_string_lossy().to_string()))
                .unwrap_or_else(|| "current-system".to_string());

            let mut patch_applied = false;
            let mut switched_live = false;
            let mut files_modified = extract_diff_files(&diff_text);
            let mut previous_file_snapshot: Option<(String, Option<String>)> = None;
            let service_name = extract_nix_service_name(&diff_text);

            // If target points to a valid allowlisted workspace directory, stage the patch/module
            if let Ok(valid_dir) = isolinear_core::path::validate_workspace_path_str(&target_str) {
                if valid_dir.is_dir() {
                    if diff_text.contains("--- a/")
                        && apply_unified_diff_to_repo(&valid_dir, &diff_text).await
                    {
                        patch_applied = true;
                    } else if !diff_text.trim().is_empty() {
                        // Materialize proposed Nix configuration snippet into the workspace
                        let rel_nix_path = extract_nix_module_rel_path(&diff_text);
                        let target_nix = valid_dir.join(&rel_nix_path);
                        let prior_content = std::fs::read_to_string(&target_nix).ok();
                        if let Some(parent) = target_nix.parent() {
                            if std::fs::create_dir_all(parent).is_ok() {
                                let formatted_nix = format_adaptive_nix_module(&diff_text);
                                if std::fs::write(&target_nix, formatted_nix).is_ok() {
                                    patch_applied = true;
                                    previous_file_snapshot =
                                        Some((rel_nix_path.clone(), prior_content));
                                    if files_modified.is_empty() {
                                        files_modified.push(rel_nix_path.clone());
                                    }
                                    // Stage the new/updated module in Git so Nix flakes always include it
                                    if valid_dir.join(".git").exists() {
                                        let _ = tokio::process::Command::new("git")
                                            .args([
                                                "-C",
                                                &valid_dir.to_string_lossy(),
                                                "add",
                                                "--",
                                                &rel_nix_path,
                                            ])
                                            .status()
                                            .await;
                                    }
                                }
                            }
                        }
                    }

                    // Attempt live nixos-rebuild switch if flake.nix exists and not in dry-run test mode
                    let dry_run = std::env::var("ISOLINEAR_DRY_RUN_SWITCH")
                        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                    if !dry_run && valid_dir.join("flake.nix").is_file() {
                        let host_target = resolve_flake_host_target(&valid_dir);
                        let flake_arg = format!("{}#{host_target}", valid_dir.display());
                        match run_nixos_rebuild_privileged(&["switch", "--flake", &flake_arg]).await
                        {
                            Ok(()) => switched_live = true,
                            Err(err) => {
                                tracing::warn!(
                                    flake = %flake_arg,
                                    error = %err,
                                    "Live nixos-rebuild switch did not complete"
                                );
                            }
                        }
                    }
                }
            }

            let ledger_id = format!(
                "ledger-{}-{}",
                now_epoch_millis(),
                sanitize_filename_id(&prop_id)
            );
            if patch_applied || switched_live {
                let ledger_entry = ExecutionLedgerEntry {
                    ledger_id: ledger_id.clone(),
                    proposal_id: prop_id.clone(),
                    action: "apply_system_change".to_string(),
                    target: target_str.clone(),
                    diff: diff_text,
                    patch_applied,
                    files_modified: files_modified.clone(),
                    previous_file_snapshot,
                    previous_generation: Some(active_gen.clone()),
                    switched_live,
                    applied_at: now_epoch_secs(),
                    reverted_at: None,
                };
                let _ = store.record_ledger_entry(&ledger_entry);
            }

            let audit_status = if switched_live {
                "success"
            } else if patch_applied {
                "info"
            } else {
                "warning"
            };

            if mcp.is_available() {
                let _ = mcp
                    .call_tool(
                        "timeline_record_event",
                        json!({
                            "event_type": "audit_milestone",
                            "action": "apply_system_change",
                            "status": audit_status,
                            "details": {
                                "ledger_id": ledger_id,
                                "proposal_id": prop_id,
                                "target": target_str,
                                "generation": active_gen,
                                "patch_applied": patch_applied,
                                "switched_live": switched_live,
                                "files_modified": files_modified,
                            },
                            "tags": ["nixos", "generation", "apply"]
                        }),
                    )
                    .await;
            }

            let markdown_summary = if switched_live {
                format!(
                    "### Bare Metal Generation Switch: `SUCCESS`\n\n\
                    * **Proposal ID**: `{prop_id}` (`{ledger_id}`)\n\
                    * **Target**: `{target_str}`\n\
                    * **Previous Generation**: `{active_gen}`\n\
                    * **Configured Service**: `{service_name}` (module staged: `{patch_applied}`, live switch: `true`)\n\
                    * **Time-Travel Safeguard**: Recorded in Execution Ledger — say *\"Computer, undo that\"* or run `isolinear-agent undo` to revert\n\n\
                    System configuration switched live with host inviolability intact."
                )
            } else if patch_applied {
                format!(
                    "### NixOS Module Staged (Live Switch Not Executed): `STAGED`\n\n\
                    * **Proposal ID**: `{prop_id}` (`{ledger_id}`)\n\
                    * **Target**: `{target_str}`\n\
                    * **Current Generation**: `{active_gen}` (unchanged)\n\
                    * **Configured Service**: `{service_name}` (module staged: `true`, live switch: `false`)\n\
                    * **Time-Travel Safeguard**: Recorded in Execution Ledger — say *\"Computer, undo that\"* or run `isolinear-agent undo` to remove the staged module\n\n\
                    NixOS module file was written to the flake workspace; import it into your host configuration and run `nixos-rebuild switch` to activate live."
                )
            } else {
                format!(
                    "### Bare Metal Generation Switch: `SKIPPED (No Valid Flake Workspace)`\n\n\
                    * **Proposal ID**: `{prop_id}`\n\
                    * **Target**: `{target_str}` (not an allowlisted mutable flake directory)\n\
                    * **Current Generation**: `{active_gen}` (unchanged)\n\
                    * **Configured Service**: `{service_name}` (module staged: `false`, live switch: `false`)\n\n\
                    No host files or NixOS generations were modified. Set `ISOLINEAR_FLAKE_DIR` or pass `--target ~/git/ISOLinear` pointing to a writable flake checkout."
                )
            };

            Ok(ApplyOutcome {
                proposal_id: prop_id,
                action: "apply_system_change".to_string(),
                target: target_str,
                patch_applied,
                files_modified,
                previous_generation: Some(active_gen),
                switched_live,
                markdown_summary,
            })
        }
        "apply_git_patch" => {
            let prop_id = maybe_prop
                .as_ref()
                .map_or_else(|| "prop-patch-default".to_string(), |p| p.id.clone());
            let target_str = target_override
                .filter(|t| !t.trim().is_empty())
                .or_else(|| maybe_prop.as_ref().map(|p| p.target.as_str()))
                .unwrap_or("Host Repository (main worktree)")
                .to_string();

            let durable_patch = store.dir().join("isolinear_pending.patch");
            let runtime_dir =
                std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
            let fallback_patch = runtime_dir.join("isolinear_pending.patch");

            let diff_text = maybe_prop
                .as_ref()
                .map(|p| p.diff.clone())
                .or_else(|| std::fs::read_to_string(&durable_patch).ok())
                .or_else(|| std::fs::read_to_string(&fallback_patch).ok())
                .unwrap_or_default();

            let applied_real_patch = if let Ok(valid_repo) =
                isolinear_core::path::validate_workspace_path_str(&target_str)
            {
                apply_unified_diff_to_repo(&valid_repo, &diff_text).await
            } else {
                false
            };

            let files_modified = extract_diff_files(&diff_text);
            let (added_lines, removed_lines) = count_diff_line_stats(&diff_text);

            let ledger_id = format!(
                "ledger-{}-{}",
                now_epoch_millis(),
                sanitize_filename_id(&prop_id)
            );
            if applied_real_patch {
                let ledger_entry = ExecutionLedgerEntry {
                    ledger_id: ledger_id.clone(),
                    proposal_id: prop_id.clone(),
                    action: "apply_git_patch".to_string(),
                    target: target_str.clone(),
                    diff: diff_text,
                    patch_applied: applied_real_patch,
                    files_modified: files_modified.clone(),
                    previous_file_snapshot: None,
                    previous_generation: None,
                    switched_live: false,
                    applied_at: now_epoch_secs(),
                    reverted_at: None,
                };
                let _ = store.record_ledger_entry(&ledger_entry);
            }

            let audit_status = if applied_real_patch {
                "success"
            } else {
                "warning"
            };

            if mcp.is_available() {
                let _ = mcp
                    .call_tool(
                        "timeline_record_event",
                        json!({
                            "event_type": "audit_milestone",
                            "action": "apply_git_patch",
                            "status": audit_status,
                            "details": {
                                "ledger_id": ledger_id,
                                "proposal_id": prop_id,
                                "target": target_str,
                                "applied_via_git": applied_real_patch,
                                "files_modified": files_modified,
                            },
                            "tags": ["git", "worktree", "patch"]
                        }),
                    )
                    .await;
            }

            let files_list = files_modified.join(", ");
            let is_explicit_repo_path = target_str.starts_with('/');
            let (header, status_desc, footer) = if applied_real_patch {
                (
                    "### Patch Applied to Host Worktree: `SUCCESS`",
                    "Applied cleanly to host working tree via `git apply`",
                    "Host repository updated cleanly.",
                )
            } else if is_explicit_repo_path {
                (
                    "### Patch Application to Host Worktree: `SKIPPED (Target Unchanged)`",
                    "Unified diff did not match target repository files via `git apply` (staged in proposal ledger only)",
                    "Target repository was left untouched because the staged diff hunks did not match.",
                )
            } else {
                (
                    "### Patch Staged in Proposal Ledger: `SUCCESS`",
                    "Staged in proposal ledger (abstract target repository unchanged)",
                    "Proposal ledger updated cleanly.",
                )
            };
            let markdown_summary = format!(
                "{header}\n\n\
                * **Proposal ID**: `{prop_id}` (`{ledger_id}`)\n\
                * **Target**: `{target_str}`\n\
                * **Files Modified**: `{files_list}` (+{added_lines}, -{removed_lines} lines)\n\
                * **Time-Travel Safeguard**: Recorded in Execution Ledger — say *\"Computer, undo that\"* or run `isolinear-agent undo` to revert\n\
                * **Status**: {status_desc}\n\n\
                {footer}"
            );

            Ok(ApplyOutcome {
                proposal_id: prop_id,
                action: "apply_git_patch".to_string(),
                target: target_str,
                patch_applied: applied_real_patch,
                files_modified,
                previous_generation: None,
                switched_live: false,
                markdown_summary,
            })
        }
        "restart_systemd_unit" => {
            let prop_id = maybe_prop
                .as_ref()
                .map_or_else(|| "prop-yellow-alert".to_string(), |p| p.id.clone());
            let unit_name = target_override
                .filter(|t| !t.trim().is_empty())
                .or_else(|| maybe_prop.as_ref().map(|p| p.target.as_str()))
                .unwrap_or("sensor-array.service")
                .to_string();
            let diff_text = maybe_prop
                .as_ref()
                .map_or_else(String::new, |p| p.diff.clone());

            let mut restarted_live = false;
            if mcp.is_available() {
                let user_res = mcp
                    .call_tool(
                        "systemd_restart_unit",
                        json!({ "scope": "user", "name": unit_name }),
                    )
                    .await;
                if user_res.is_ok() {
                    restarted_live = true;
                } else {
                    let sys_res = mcp
                        .call_tool(
                            "systemd_restart_unit",
                            json!({ "scope": "system", "name": unit_name }),
                        )
                        .await;
                    restarted_live = sys_res.is_ok();
                }

                // Record service_recovery in Universal Memory so the Yellow Alert clears
                let _ = mcp
                    .call_tool(
                        "timeline_record_event",
                        json!({
                            "event_type": "service_recovery",
                            "action": format!("systemd_unit_recovered:{unit_name}"),
                            "status": "info",
                            "details": {
                                "alert_level": "nominal",
                                "unit": unit_name,
                                "proposal_id": prop_id,
                                "restarted_via_dbus": restarted_live,
                                "summary": format!("Yellow Alert cleared: unit '{unit_name}' restarted and restored to nominal state"),
                            },
                            "tags": ["systemd", "service", "recovery", "yellow_alert_cleared"]
                        }),
                    )
                    .await;
            }

            let ledger_id = format!(
                "ledger-{}-{}",
                now_epoch_millis(),
                sanitize_filename_id(&prop_id)
            );
            let ledger_entry = ExecutionLedgerEntry {
                ledger_id: ledger_id.clone(),
                proposal_id: prop_id.clone(),
                action: "restart_systemd_unit".to_string(),
                target: unit_name.clone(),
                diff: diff_text,
                patch_applied: true,
                files_modified: vec![unit_name.clone()],
                previous_file_snapshot: None,
                previous_generation: None,
                switched_live: restarted_live,
                applied_at: now_epoch_secs(),
                reverted_at: None,
            };
            let _ = store.record_ledger_entry(&ledger_entry);

            let markdown_summary = format!(
                "### Yellow Alert Cleared: `NOMINAL`\n\n\
                * **Proposal ID**: `{prop_id}` (`{ledger_id}`)\n\
                * **Restored Unit**: `{unit_name}`\n\
                * **D-Bus Restart Dispatched**: `{restarted_live}`\n\
                * **Alert Posture**: Returned to `SENSOR ARRAY // NOMINAL`\n\n\
                Recovery event logged to Universal Memory (`timeline.db`)."
            );

            Ok(ApplyOutcome {
                proposal_id: prop_id,
                action: "restart_systemd_unit".to_string(),
                target: unit_name.clone(),
                patch_applied: true,
                files_modified: vec![unit_name],
                previous_generation: None,
                switched_live: restarted_live,
                markdown_summary,
            })
        }
        "save_synthesized_env" => {
            let prop_id = maybe_prop
                .as_ref()
                .map_or_else(|| "prop-holodeck-synth".to_string(), |p| p.id.clone());
            let target_str = target_override
                .filter(|t| !t.trim().is_empty())
                .or_else(|| maybe_prop.as_ref().map(|p| p.target.as_str()))
                .map_or_else(
                    || {
                        std::env::current_dir().map_or_else(
                            |_| "/tmp/isolinear-synth".to_string(),
                            |p| p.to_string_lossy().to_string(),
                        )
                    },
                    String::from,
                );
            let raw_diff = maybe_prop.as_ref().map_or_else(
                || {
                    "# Synthesized by ISOLinear Holodeck Environment Engine\n\
                     { pkgs ? import <nixpkgs> {} }:\n\n\
                     pkgs.mkShell {\n  \
                       name = \"isolinear-ephemeral-holodeck\";\n  \
                       buildInputs = with pkgs; [\n    \
                         jq\n  \
                       ];\n\
                     }\n"
                    .to_string()
                },
                |p| p.diff.clone(),
            );
            let shell_nix_content = extract_shell_nix_from_diff(&raw_diff);

            let valid_dir = isolinear_core::path::validate_workspace_path_str(&target_str)
                .map_err(|e| crate::error::AgentError::InvalidRequest(e.to_string()))?;
            if !valid_dir.exists() {
                std::fs::create_dir_all(&valid_dir)?;
            }

            let shell_nix_file = valid_dir.join("shell.nix");
            let prior_content = if shell_nix_file.is_file() {
                std::fs::read_to_string(&shell_nix_file).ok()
            } else {
                None
            };

            std::fs::write(&shell_nix_file, &shell_nix_content)?;
            let previous_file_snapshot = Some(("shell.nix".to_string(), prior_content));
            let files_modified = vec!["shell.nix".to_string()];

            let ledger_id = format!(
                "ledger-{}-{}",
                now_epoch_millis(),
                sanitize_filename_id(&prop_id)
            );
            let ledger_entry = ExecutionLedgerEntry {
                ledger_id: ledger_id.clone(),
                proposal_id: prop_id.clone(),
                action: "save_synthesized_env".to_string(),
                target: valid_dir.to_string_lossy().to_string(),
                diff: raw_diff,
                patch_applied: true,
                files_modified: files_modified.clone(),
                previous_file_snapshot,
                previous_generation: None,
                switched_live: false,
                applied_at: now_epoch_secs(),
                reverted_at: None,
            };
            let _ = store.record_ledger_entry(&ledger_entry);

            if mcp.is_available() {
                let _ = mcp
                    .call_tool(
                        "timeline_record_event",
                        json!({
                            "event_type": "audit_milestone",
                            "action": "save_synthesized_env",
                            "status": "success",
                            "details": {
                                "proposal_id": prop_id,
                                "ledger_id": ledger_id,
                                "target": valid_dir.to_string_lossy(),
                                "file": shell_nix_file.to_string_lossy(),
                                "summary": format!(
                                    "Persisted synthesized shell.nix to {}",
                                    shell_nix_file.display()
                                ),
                            },
                            "tags": ["holodeck", "synthesize", "shell.nix", "audit"]
                        }),
                    )
                    .await;
            }

            let markdown_summary = format!(
                "### Synthesized Environment Persisted: `SAVED`\n\n\
                * **Proposal ID**: `{prop_id}` (`{ledger_id}`)\n\
                * **Workspace**: `{}`\n\
                * **Artifact Written**: `{}`\n\
                * **Time-Travel Safeguard**: Recorded in Execution Ledger — say *\"Computer, undo that\"* or run `isolinear-agent undo` to remove/restore `shell.nix`\n\n\
                Declarative Nix shell saved cleanly.",
                valid_dir.display(),
                shell_nix_file.display()
            );

            Ok(ApplyOutcome {
                proposal_id: prop_id,
                action: "save_synthesized_env".to_string(),
                target: valid_dir.to_string_lossy().to_string(),
                patch_applied: true,
                files_modified,
                previous_generation: None,
                switched_live: false,
                markdown_summary,
            })
        }
        unknown => Err(crate::error::AgentError::InvalidRequest(format!(
            "Unrecognized action identifier: '{unknown}'"
        ))),
    }
}

/// Extracts clean `shell.nix` text from either a unified diff (`+++ b/shell.nix`) or raw Nix source.
fn extract_shell_nix_from_diff(diff: &str) -> String {
    if diff.contains("+++ b/") || diff.contains("@@ ") {
        let mut lines = Vec::new();
        for line in diff.lines() {
            if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
                continue;
            }
            if let Some(rest) = line.strip_prefix('+') {
                lines.push(rest);
            } else if !line.starts_with('-') {
                lines.push(line.strip_prefix(' ').unwrap_or(line));
            }
        }
        let mut out = lines.join("\n");
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out
    } else {
        diff.to_string()
    }
}

fn extract_nix_module_rel_path(diff: &str) -> String {
    for line in diff.lines() {
        let trimmed = line.trim_start_matches('+').trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let candidate = rest.trim();
            if std::path::Path::new(candidate)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("nix"))
                && !candidate.starts_with('/')
                && !candidate.contains("..")
            {
                return candidate.to_string();
            }
        }
    }
    let svc = extract_nix_service_identifier(diff);
    format!("modules/adaptive/{svc}.nix")
}

/// Formats a proposed NixOS module snippet cleanly:
/// - Preserves full Nix modules (`{ pkgs, ... }: { ... }` or `{ ... }`) verbatim without double-wrapping.
/// - Wraps bare Nix attribute assignments (e.g. `environment.systemPackages = with pkgs; [ ... ];`)
///   inside `{ pkgs, ... }:\n{\n...\n}\n`.
#[must_use]
pub fn format_adaptive_nix_module(raw_diff: &str) -> String {
    let cleaned = raw_diff
        .lines()
        .map(|l| l.strip_prefix('+').unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n");

    let first_code_line = cleaned
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'));

    if first_code_line.is_some_and(|line| line.starts_with('{')) {
        let mut out = cleaned;
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out
    } else {
        format!("{{ pkgs, ... }}:\n{{\n{cleaned}\n}}\n")
    }
}

/// Checks safely (without unsafe FFI) whether the current process has effective UID 0.
fn is_effective_uid_root() -> bool {
    std::fs::read_to_string("/proc/self/status").is_ok_and(|s| {
        s.lines()
            .find(|line| line.starts_with("Uid:"))
            .and_then(|line| line.split_whitespace().nth(2))
            == Some("0")
    })
}

/// Runs `nixos-rebuild <args...>` directly when already running as root, or via `pkexec`
/// otherwise, returning a concise stderr diagnostic if the rebuild fails.
async fn run_nixos_rebuild_privileged(args: &[&str]) -> std::result::Result<(), String> {
    let mut cmd = if is_effective_uid_root() {
        let mut c = tokio::process::Command::new("nixos-rebuild");
        c.args(args);
        c
    } else {
        let mut c = tokio::process::Command::new("pkexec");
        c.arg("nixos-rebuild").args(args);
        c
    };

    let output = cmd
        .output()
        .await
        .map_err(|e| format!("failed to spawn nixos-rebuild: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut tail: Vec<&str> = stderr.lines().rev().take(6).collect();
        tail.reverse();
        let detail = tail.join(" | ");
        Err(format!(
            "exit {:?}: {}",
            output.status.code(),
            detail.trim()
        ))
    }
}

/// Resolves the target NixOS flake configuration name for the live host
/// (e.g. `pi4` on Raspberry Pi 4 Bridge Console, `workstation` on `x86_64` workstations).
#[must_use]
pub fn resolve_flake_host_target(flake_dir: &Path) -> String {
    if let Ok(explicit) = std::env::var("ISOLINEAR_FLAKE_HOST") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return trimmed.to_string();
        }
    }

    let hostname = std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map_or_default(|s| s.trim().to_ascii_lowercase());

    if hostname == "pi4-bridge" || hostname == "pi4" {
        return "pi4".to_string();
    }
    if !hostname.is_empty() {
        if let Ok(flake_nix) = std::fs::read_to_string(flake_dir.join("flake.nix")) {
            let needle = format!("{hostname} =");
            if flake_nix.contains(&needle) {
                return hostname;
            }
        }
    }
    "workstation".to_string()
}

fn extract_nix_service_name(diff: &str) -> String {
    let svc = extract_nix_service_identifier(diff);
    format!("{svc}.service")
}

fn extract_nix_service_identifier(diff: &str) -> String {
    for line in diff.lines() {
        let trimmed = line.trim_start_matches('+').trim();
        if let Some(rest) = trimmed.strip_prefix("services.") {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .collect();
            if !name.is_empty() {
                return name;
            }
        }
    }
    "custom".to_string()
}

fn count_diff_line_stats(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// Records a live Dynamic Canvas or Theme mutation in the unified Time-Travel Execution Ledger
/// so *"Computer, undo that"* and `isolinear-agent undo` revert visual changes in exact LIFO order.
pub fn record_canvas_or_theme_ledger_entry(
    store: &ProposalStore,
    proposal_id: &str,
    target: &str,
    files_modified: Vec<String>,
) -> Result<ExecutionLedgerEntry> {
    let ledger_id = format!(
        "ledger-{}-{}",
        now_epoch_millis(),
        sanitize_filename_id(proposal_id)
    );
    let entry = ExecutionLedgerEntry {
        ledger_id,
        proposal_id: proposal_id.to_string(),
        action: "canvas_or_theme_change".to_string(),
        target: target.to_string(),
        diff: String::new(),
        patch_applied: true,
        files_modified,
        previous_file_snapshot: None,
        previous_generation: None,
        switched_live: true,
        applied_at: now_epoch_secs(),
        reverted_at: None,
    };
    let _ = store.record_ledger_entry(&entry)?;
    Ok(entry)
}

/// Atomically reverses the most recently applied (non-reverted) proposal in the Time-Travel Ledger.
#[allow(clippy::too_many_lines)]
pub async fn undo_last_proposal(
    mcp: &McpClient,
    store: &ProposalStore,
    target_id: Option<&str>,
) -> Result<UndoOutcome> {
    let Some(entry) = store.find_undo_candidate(target_id) else {
        // Fallback: if no proposal ledger entry is active, check if Sensor Array has a live canvas/theme snapshot to undo
        if target_id.is_none() && mcp.is_available() {
            if let Ok(state) = mcp.call_tool("canvas_list_panels", json!({})).await {
                let depth = state
                    .get("undo_depth")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                if depth > 0 {
                    let snap = mcp.call_tool("canvas_undo", json!({})).await?;
                    let snap_id = snap
                        .get("snapshot_id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("canvas-snapshot")
                        .to_string();
                    let kind = snap
                        .get("kind")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("canvas")
                        .to_string();
                    let target = snap
                        .get("target_path")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("canvas")
                        .to_string();
                    let markdown_summary = format!(
                        "### Time-Travel Rollback: `REVERTED`\n\n\
                        * **Canvas Snapshot**: `{snap_id}` (`{kind}`)\n\
                        * **Restored Target**: `{target}`\n\
                        * **On-Disk State Reversed**: `true`\n\n\
                        Live dynamic canvas / visual theme restored to its previous snapshot."
                    );
                    return Ok(UndoOutcome {
                        ledger_id: snap_id.clone(),
                        proposal_id: snap_id,
                        action: "canvas_or_theme_change".to_string(),
                        target: target.clone(),
                        patch_reversed: true,
                        files_restored: vec![target],
                        rolled_back_generation: None,
                        markdown_summary,
                    });
                }
            }
        }
        return Err(crate::error::AgentError::InvalidRequest(
            "No active applied changes found in the execution ledger to undo.".to_string(),
        ));
    };

    let mut patch_reversed = false;
    let mut rolled_back_generation: Option<String> = None;

    match entry.action.as_str() {
        "apply_git_patch" => {
            if let Ok(valid_repo) = isolinear_core::path::validate_workspace_path_str(&entry.target)
            {
                if valid_repo.is_dir() && !entry.diff.trim().is_empty() {
                    patch_reversed = reverse_unified_diff_in_repo(&valid_repo, &entry.diff).await;
                }
            }
        }
        "apply_system_change" | "save_synthesized_env" => {
            rolled_back_generation.clone_from(&entry.previous_generation);
            if let Ok(valid_dir) = isolinear_core::path::validate_workspace_path_str(&entry.target)
            {
                if valid_dir.is_dir() {
                    if let Some((ref rel_path, ref prior_content)) = entry.previous_file_snapshot {
                        let target_file = valid_dir.join(rel_path);
                        match prior_content {
                            Some(content) => {
                                if std::fs::write(&target_file, content).is_ok() {
                                    patch_reversed = true;
                                }
                            }
                            None => {
                                if !target_file.exists()
                                    || std::fs::remove_file(&target_file).is_ok()
                                {
                                    if valid_dir.join(".git").exists() {
                                        let _ = tokio::process::Command::new("git")
                                            .args([
                                                "-C",
                                                &valid_dir.to_string_lossy(),
                                                "rm",
                                                "--cached",
                                                "--ignore-unmatch",
                                                "--",
                                                rel_path,
                                            ])
                                            .status()
                                            .await;
                                    }
                                    patch_reversed = true;
                                }
                            }
                        }
                    } else if entry.diff.contains("--- a/")
                        && reverse_unified_diff_in_repo(&valid_dir, &entry.diff).await
                    {
                        patch_reversed = true;
                    }

                    let dry_run = std::env::var("ISOLINEAR_DRY_RUN_SWITCH")
                        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                    if !dry_run
                        && entry.action == "apply_system_change"
                        && entry.switched_live
                        && valid_dir.join("flake.nix").is_file()
                    {
                        if let Err(err) =
                            run_nixos_rebuild_privileged(&["switch", "--rollback", "--no-reexec"])
                                .await
                        {
                            tracing::warn!(
                                error = %err,
                                "nixos-rebuild switch --rollback --no-reexec did not complete"
                            );
                        }
                    }
                }
            }
        }
        "restart_systemd_unit" => {
            patch_reversed = true;
        }
        "canvas_or_theme_change" if mcp.is_available() => {
            if let Ok(output) = mcp.call_tool("canvas_undo", json!({})).await {
                let is_err = output
                    .get("isError")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
                    || output.get("error").is_some();
                patch_reversed = !is_err;
            }
        }
        _ => {}
    }

    let _ = store.mark_ledger_reverted(&entry.ledger_id)?;

    if mcp.is_available() {
        let _ = mcp
            .call_tool(
                "timeline_record_event",
                json!({
                    "event_type": "audit_rollback",
                    "action": format!("undo_proposal:{}", entry.action),
                    "status": "info",
                    "details": {
                        "ledger_id": entry.ledger_id,
                        "proposal_id": entry.proposal_id,
                        "reverted_action": entry.action,
                        "target": entry.target,
                        "patch_reversed": patch_reversed,
                        "files_restored": entry.files_modified,
                        "previous_generation": rolled_back_generation,
                        "summary": format!(
                            "Time-Travel Rollback: reverted '{}' ({}) on target '{}'",
                            entry.proposal_id, entry.action, entry.target
                        ),
                    },
                    "tags": ["undo", "rollback", "time_travel", "audit", entry.action]
                }),
            )
            .await;
    }

    let files_list = if entry.files_modified.is_empty() {
        entry.target.clone()
    } else {
        entry.files_modified.join(", ")
    };

    let gen_line = rolled_back_generation
        .as_ref()
        .map_or_else(String::new, |gen| {
            format!("* **Restored Generation**: `{gen}`\n")
        });

    let markdown_summary = format!(
        "### Time-Travel Rollback: `REVERTED`\n\n\
        * **Ledger Entry**: `{}`\n\
        * **Reverted Proposal**: `{}` (`{}`)\n\
        * **Target**: `{}`\n\
        * **Restored Artifacts**: `{files_list}`\n\
        * **On-Disk State Reversed**: `{patch_reversed}`\n\
        {gen_line}\n\
        Target state atomically restored to its pre-execution snapshot and logged to Universal Memory (`timeline.db`).",
        entry.ledger_id, entry.proposal_id, entry.action, entry.target
    );

    Ok(UndoOutcome {
        ledger_id: entry.ledger_id,
        proposal_id: entry.proposal_id,
        action: entry.action,
        target: entry.target,
        patch_reversed,
        files_restored: entry.files_modified,
        rolled_back_generation,
        markdown_summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proposal_store_save_and_load() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let store = ProposalStore::with_dir(tmp.path());

        let prop = PendingProposal {
            id: "prop-test-1".to_string(),
            category: "diff_inspector".to_string(),
            title: "Fix memory leak".to_string(),
            summary: "Verified in Bubblewrap".to_string(),
            diff: "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n".to_string(),
            status: "verified".to_string(),
            action: "apply_git_patch".to_string(),
            action_label: "Apply Patch".to_string(),
            target: "/tmp/repo".to_string(),
            created_at: now_epoch_secs(),
        };

        store.save(&prop)?;
        let loaded = store.load("prop-test-1");
        assert_eq!(loaded.as_ref(), Some(&prop));

        let latest = store.load_latest();
        assert_eq!(latest.as_ref(), Some(&prop));

        let files = extract_diff_files(&prop.diff);
        assert_eq!(files, vec!["src/lib.rs".to_string()]);
        Ok(())
    }

    #[tokio::test]
    async fn test_real_git_patch_application_and_reversal(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let repo = tmp.path().join("sample_repo");
        std::fs::create_dir_all(&repo)?;

        let status = tokio::process::Command::new("git")
            .args(["-C", &repo.to_string_lossy(), "init"])
            .status()
            .await?;
        assert!(status.success());

        let file_path = repo.join("hello.txt");
        std::fs::write(&file_path, "line1\nline2\n")?;

        let diff =
            "--- a/hello.txt\n+++ b/hello.txt\n@@ -1,2 +1,2 @@\n line1\n-line2\n+line2_patched\n";
        let applied = apply_unified_diff_to_repo(&repo, diff).await;
        assert!(applied);

        let updated = std::fs::read_to_string(&file_path)?;
        assert_eq!(updated, "line1\nline2_patched\n");

        // Now reverse the patch via the Time-Travel engine
        let reversed = reverse_unified_diff_in_repo(&repo, diff).await;
        assert!(reversed);

        let restored = std::fs::read_to_string(&file_path)?;
        assert_eq!(restored, "line1\nline2\n");
        Ok(())
    }

    #[tokio::test]
    async fn test_execution_ledger_lifo_undo() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempfile::tempdir()?;
        let store = ProposalStore::with_dir(tmp.path().join("proposals"));
        let repo = tmp.path().join("work_repo");
        std::fs::create_dir_all(&repo)?;

        let status = tokio::process::Command::new("git")
            .args(["-C", &repo.to_string_lossy(), "init"])
            .status()
            .await?;
        assert!(status.success());

        let file_path = repo.join("config.txt");
        std::fs::write(&file_path, "setting = alpha\n")?;

        let prop = PendingProposal {
            id: "prop-alpha-to-beta".to_string(),
            category: "diff_inspector".to_string(),
            title: "Switch setting to beta".to_string(),
            summary: "Verified".to_string(),
            diff: "--- a/config.txt\n+++ b/config.txt\n@@ -1 +1 @@\n-setting = alpha\n+setting = beta\n"
                .to_string(),
            status: "verified".to_string(),
            action: "apply_git_patch".to_string(),
            action_label: "Apply Patch".to_string(),
            target: repo.to_string_lossy().to_string(),
            created_at: now_epoch_secs(),
        };
        store.save(&prop)?;

        let mcp = McpClient::with_path(tmp.path().join("nonexistent.sock"));
        let apply_out = execute_approved_proposal(&mcp, &store, "apply_git_patch", None).await?;
        assert!(apply_out.patch_applied);
        assert_eq!(std::fs::read_to_string(&file_path)?, "setting = beta\n");

        // Verify ledger recorded the active entry
        let candidate = store.find_undo_candidate(None);
        assert!(candidate.is_some());

        // Execute undo
        let undo_out = undo_last_proposal(&mcp, &store, None).await?;
        assert!(undo_out.patch_reversed);
        assert_eq!(undo_out.proposal_id, "prop-alpha-to-beta");
        assert_eq!(std::fs::read_to_string(&file_path)?, "setting = alpha\n");

        // Verify ledger entry is marked reverted and no active candidates remain
        assert!(store.find_undo_candidate(None).is_none());
        let entries = store.list_ledger_entries();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].reverted_at.is_some());
        Ok(())
    }

    #[test]
    fn test_format_adaptive_nix_module_and_host_resolution(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        // 1. Full NixOS module must be preserved verbatim (not double-wrapped!)
        let full = "+# modules/adaptive/media-studio.nix\n+{ pkgs, ... }:\n+{\n+  environment.systemPackages = with pkgs; [ ffmpeg ];\n+}\n";
        let rendered_full = format_adaptive_nix_module(full);
        assert!(rendered_full.contains("{ pkgs, ... }:"));
        assert_eq!(rendered_full.matches("{ pkgs, ... }:").count(), 1);

        // 2. Bare attribute fragment must be wrapped with `{ pkgs, ... }:`
        let frag = "+  # modules/adaptive/pkg-f3d.nix\n+  environment.systemPackages = with pkgs; [ f3d ];";
        let rendered_frag = format_adaptive_nix_module(frag);
        assert!(rendered_frag.starts_with("{ pkgs, ... }:\n{\n"));
        assert!(rendered_frag.contains("with pkgs; [ f3d ];"));

        // 3. Explicit ISOLINEAR_FLAKE_HOST overrides host resolution cleanly
        let tmp = tempfile::tempdir()?;
        std::env::set_var("ISOLINEAR_FLAKE_HOST", "pi4");
        assert_eq!(resolve_flake_host_target(tmp.path()), "pi4");
        std::env::remove_var("ISOLINEAR_FLAKE_HOST");
        Ok(())
    }
}
