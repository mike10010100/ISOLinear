//! Ephemeral Git Worktree isolation for the Holodeck engine.
//!
//! Allocates a detached, throwaway Git worktree coupled with the sandboxed
//! execution environment, ensuring host repository working copies remain pristine.
//! Automatically captures patches and cleans up worktrees upon exit.

use crate::error::{HolodeckError, Result};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use tokio::process::Command;
use tracing::{debug, info};

/// Configuration for an ephemeral Git worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitWorktreeConfig {
    /// Host path to the Git repository.
    pub repo_path: PathBuf,
    /// Git commit, branch, or tag reference to checkout (default: `"HEAD"`).
    pub commit_ish: Option<String>,
    /// Whether to capture git diff before destroying the worktree (default: `true`).
    pub capture_diff: bool,
}

impl GitWorktreeConfig {
    /// Creates a new worktree configuration for the given repository path.
    #[must_use]
    pub fn new(repo_path: impl Into<PathBuf>) -> Self {
        Self {
            repo_path: repo_path.into(),
            commit_ish: None,
            capture_diff: true,
        }
    }

    /// Sets the commit, branch, or tag to check out.
    #[must_use]
    pub fn with_commit_ish(mut self, commit_ish: impl Into<String>) -> Self {
        self.commit_ish = Some(commit_ish.into());
        self
    }

    /// Sets whether to capture diffs before teardown.
    #[must_use]
    pub const fn with_capture_diff(mut self, capture: bool) -> Self {
        self.capture_diff = capture;
        self
    }
}

/// Discovers the path to the `git` binary.
pub fn find_git_bin() -> Result<PathBuf> {
    if let Ok(env_override) = std::env::var("GIT_BIN") {
        let trimmed = env_override.trim();
        if trimmed.is_empty() || trimmed == "disabled" || trimmed == "none" {
            return Err(HolodeckError::Worktree(
                "git binary is explicitly disabled via GIT_BIN".to_string(),
            ));
        }
        let custom = PathBuf::from(trimmed);
        if custom.is_file() {
            return Ok(custom);
        }
        return Err(HolodeckError::Worktree(format!(
            "Custom GIT_BIN '{trimmed}' not found or not a file"
        )));
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("git");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    for fallback in ["/run/current-system/sw/bin/git", "/usr/bin/git", "/bin/git"] {
        let p = PathBuf::from(fallback);
        if p.is_file() {
            return Ok(p);
        }
    }

    Err(HolodeckError::Worktree(
        "git binary not found in PATH or system fallback locations".to_string(),
    ))
}

/// Validates that `commit_ish` is a safe git reference without injection vulnerabilities.
pub fn validate_commit_ish(commit_ish: &str) -> Result<()> {
    let trimmed = commit_ish.trim();
    if trimmed.is_empty() {
        return Err(HolodeckError::InvalidConfig(
            "Git commit/reference cannot be empty".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(HolodeckError::SecurityViolation(format!(
            "Git reference cannot start with '-': '{trimmed}'"
        )));
    }
    // Check for allowed characters: alphanumeric, ., /, -, _, ^, ~, @
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || c == '.'
            || c == '/'
            || c == '-'
            || c == '_'
            || c == '^'
            || c == '~'
            || c == '@'
    }) {
        return Err(HolodeckError::SecurityViolation(format!(
            "Git reference contains forbidden characters: '{trimmed}'"
        )));
    }
    Ok(())
}

async fn verify_git_repo(repo_path: &Path, git_bin: &Path) -> Result<()> {
    let mut check_cmd = Command::new(git_bin);
    check_cmd.args(["-C", &repo_path.to_string_lossy(), "rev-parse", "--git-dir"]);
    let output = check_cmd.output().await.map_err(|e| {
        HolodeckError::Worktree(format!(
            "Failed to verify git repository at {}: {e}",
            repo_path.display()
        ))
    })?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(HolodeckError::Worktree(format!(
            "Path '{}' is not a valid Git repository: {}",
            repo_path.display(),
            err.trim()
        )));
    }
    Ok(())
}

/// An RAII guard representing an active ephemeral Git worktree.
///
/// Automatically ensures that `git worktree remove --force` and `worktree prune`
/// are called when dropped, preventing leaked worktrees on the host system.
#[derive(Debug)]
pub struct EphemeralWorktree {
    repo_path: PathBuf,
    worktree_path: PathBuf,
    git_bin: PathBuf,
    capture_diff: bool,
    cleaned_up: bool,
}

impl EphemeralWorktree {
    /// Creates a new ephemeral worktree according to the provided configuration.
    pub async fn create(config: &GitWorktreeConfig) -> Result<Self> {
        let validated_repo = isolinear_core::path::validate_workspace_path(&config.repo_path)
            .map_err(HolodeckError::from)?;

        let commit_ish = config.commit_ish.as_deref().unwrap_or("HEAD");
        validate_commit_ish(commit_ish)?;

        let git_bin = find_git_bin()?;

        if !validated_repo.is_dir() {
            return Err(HolodeckError::Worktree(format!(
                "Repository path does not exist or is not a directory: {}",
                validated_repo.display()
            )));
        }

        verify_git_repo(&validated_repo, &git_bin).await?;

        // Allocate a secure, unique temporary directory
        let temp_dir = tempfile::Builder::new()
            .prefix("holodeck-wt-")
            .tempdir()
            .map_err(|e| {
                HolodeckError::Worktree(format!(
                    "Failed to create temporary directory for worktree: {e}"
                ))
            })?;

        let worktree_path = temp_dir.keep();
        // Remove the empty directory so git worktree add creates it fresh
        let _ = std::fs::remove_dir(&worktree_path);

        info!(
            repo = %validated_repo.display(),
            worktree = %worktree_path.display(),
            ref_name = %commit_ish,
            "Provisioning ephemeral Git worktree"
        );

        let mut add_cmd = Command::new(&git_bin);
        add_cmd.args([
            "-C",
            &validated_repo.to_string_lossy(),
            "worktree",
            "add",
            "--detach",
            &worktree_path.to_string_lossy(),
            commit_ish,
        ]);

        let add_out = add_cmd.output().await.map_err(|e| {
            HolodeckError::Worktree(format!("Failed to execute 'git worktree add': {e}"))
        })?;

        if !add_out.status.success() {
            let err = String::from_utf8_lossy(&add_out.stderr);
            return Err(HolodeckError::Worktree(format!(
                "git worktree add failed (exit code {}): {}",
                add_out.status.code().unwrap_or(-1),
                err.trim()
            )));
        }

        Ok(Self {
            repo_path: validated_repo,
            worktree_path,
            git_bin,
            capture_diff: config.capture_diff,
            cleaned_up: false,
        })
    }

    /// Returns the absolute path to the ephemeral worktree on disk.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.worktree_path
    }

    /// Captures the current unified diff against `HEAD` (including untracked files)
    /// without destroying the worktree.
    pub async fn capture_diff(&self) -> Result<Option<String>> {
        if !self.worktree_path.exists() {
            return Ok(None);
        }
        let mut add_n = Command::new(&self.git_bin);
        add_n.args([
            "-C",
            &self.worktree_path.to_string_lossy(),
            "add",
            "-N",
            ".",
        ]);
        let _ = add_n.output().await;

        let mut diff_cmd = Command::new(&self.git_bin);
        diff_cmd.args(["-C", &self.worktree_path.to_string_lossy(), "diff", "HEAD"]);
        match diff_cmd.output().await {
            Ok(out) if out.status.success() => {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                if s.trim().is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(s))
                }
            }
            _ => Ok(None),
        }
    }

    /// Captures any diffs generated in the worktree and cleans it up.
    ///
    /// Returns `Some(diff_string)` if changes were detected and `capture_diff` is true.
    pub async fn cleanup(&mut self) -> Result<Option<String>> {
        if self.cleaned_up {
            return Ok(None);
        }
        self.cleaned_up = true;

        let diff = if self.capture_diff && self.worktree_path.exists() {
            self.capture_diff().await.ok().flatten()
        } else {
            None
        };

        info!(
            repo = %self.repo_path.display(),
            worktree = %self.worktree_path.display(),
            "Cleaning up ephemeral Git worktree"
        );

        let mut rm_cmd = Command::new(&self.git_bin);
        rm_cmd.args([
            "-C",
            &self.repo_path.to_string_lossy(),
            "worktree",
            "remove",
            "--force",
            &self.worktree_path.to_string_lossy(),
        ]);

        if let Ok(out) = rm_cmd.output().await {
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                debug!(
                    worktree = %self.worktree_path.display(),
                    error = %err.trim(),
                    "git worktree remove reported notice"
                );
            }
        }

        // Prune stale worktrees
        let mut prune_cmd = Command::new(&self.git_bin);
        prune_cmd.args(["-C", &self.repo_path.to_string_lossy(), "worktree", "prune"]);
        let _ = prune_cmd.output().await;

        // Ensure directory is deleted from filesystem if still present
        if self.worktree_path.exists() {
            let _ = std::fs::remove_dir_all(&self.worktree_path);
        }

        Ok(diff)
    }
}

impl Drop for EphemeralWorktree {
    fn drop(&mut self) {
        if !self.cleaned_up {
            self.cleaned_up = true;
            let _ = StdCommand::new(&self.git_bin)
                .args([
                    "-C",
                    &self.repo_path.to_string_lossy(),
                    "worktree",
                    "remove",
                    "--force",
                    &self.worktree_path.to_string_lossy(),
                ])
                .output();
            let _ = StdCommand::new(&self.git_bin)
                .args(["-C", &self.repo_path.to_string_lossy(), "worktree", "prune"])
                .output();
            if self.worktree_path.exists() {
                let _ = std::fs::remove_dir_all(&self.worktree_path);
            }
        }
    }
}
