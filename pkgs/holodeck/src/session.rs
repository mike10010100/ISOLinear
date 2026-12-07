//! Stateful Multi-Step Git Worktree Sessions (`holodeck::session`).
//!
//! Allows the Ship's Computer (or human operator) to allocate a persistent detached
//! Git worktree, run multiple sequential sandboxed commands inside it (edit -> compile ->
//! test -> refine), inspect cumulative diffs at any time, and tear it down cleanly
//! without touching the host working tree.

use crate::error::{HolodeckError, Result};
use crate::sandbox::{run_sandbox, ResourceLimits, SandboxConfig, SandboxOutput};
use crate::worktree::{EphemeralWorktree, GitWorktreeConfig};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

/// Metadata describing an active multi-step Holodeck worktree session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorktreeSessionInfo {
    /// Unique session identifier (e.g. `wt-1735000000-1`).
    pub session_id: String,
    /// Host Git repository path from which this session was branched.
    pub repo_path: String,
    /// Isolated worktree directory path on disk.
    pub worktree_path: String,
    /// Unix epoch timestamp when created.
    pub created_at: u64,
    /// Number of commands executed in this session so far.
    pub exec_count: u64,
}

/// Summary returned when destroying a stateful worktree session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeSessionDestroyResult {
    /// Destroyed session identifier.
    pub session_id: String,
    /// Cumulative unified diff produced during the session, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_diff: Option<String>,
    /// Number of commands executed before teardown.
    pub exec_count: u64,
}

struct ManagedSession {
    info: WorktreeSessionInfo,
    worktree: EphemeralWorktree,
}

/// Thread-safe registry of active stateful Holodeck worktree sessions.
#[derive(Default)]
pub struct WorktreeSessionManager {
    sessions: Mutex<HashMap<String, ManagedSession>>,
}

impl std::fmt::Debug for WorktreeSessionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorktreeSessionManager").finish()
    }
}

impl WorktreeSessionManager {
    /// Creates an empty `WorktreeSessionManager`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Allocates a new detached Git worktree session for `repo_path`.
    pub async fn create_session(
        &self,
        repo_path: PathBuf,
        commit_ish: Option<String>,
    ) -> Result<WorktreeSessionInfo> {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let mut cfg = GitWorktreeConfig::new(repo_path.clone()).with_capture_diff(true);
        if let Some(ref c) = commit_ish {
            cfg = cfg.with_commit_ish(c.clone());
        }
        let worktree = EphemeralWorktree::create(&cfg).await?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("wt-{now}-{seq}");

        let info = WorktreeSessionInfo {
            session_id: session_id.clone(),
            repo_path: repo_path.to_string_lossy().to_string(),
            worktree_path: worktree.path().to_string_lossy().to_string(),
            created_at: now,
            exec_count: 0,
        };

        let mut guard = self.sessions.lock().await;
        guard.insert(
            session_id,
            ManagedSession {
                info: info.clone(),
                worktree,
            },
        );
        drop(guard);

        Ok(info)
    }

    /// Executes a command inside an active stateful worktree session via Bubblewrap.
    ///
    /// Drops the session map mutex before awaiting `run_sandbox` to avoid lock contention.
    pub async fn exec_in_session(
        &self,
        session_id: &str,
        command: Vec<String>,
        network: bool,
        env: HashMap<String, String>,
        timeout_secs: u64,
        limits: ResourceLimits,
    ) -> Result<SandboxOutput> {
        let worktree_path = {
            let mut guard = self.sessions.lock().await;
            let path = {
                let session = guard.get_mut(session_id).ok_or_else(|| {
                    HolodeckError::InvalidConfig(format!(
                        "Unknown Holodeck worktree session '{session_id}'"
                    ))
                })?;
                session.info.exec_count = session.info.exec_count.saturating_add(1);
                session.worktree.path().to_path_buf()
            };
            drop(guard);
            path
        };

        let cfg = SandboxConfig {
            workspace: Some(worktree_path),
            worktree: None,
            network,
            allow_wayland: false,
            env,
            ro_binds: Vec::new(),
            rw_binds: Vec::new(),
            command,
            timeout_secs,
            limits,
        };

        run_sandbox(cfg).await
    }

    /// Captures the live cumulative `git diff HEAD` of an active session without tearing it down.
    pub async fn diff_session(&self, session_id: &str) -> Result<Option<String>> {
        let (worktree_path, git_bin) = {
            let guard = self.sessions.lock().await;
            let path = {
                let session = guard.get(session_id).ok_or_else(|| {
                    HolodeckError::InvalidConfig(format!(
                        "Unknown Holodeck worktree session '{session_id}'"
                    ))
                })?;
                session.worktree.path().to_path_buf()
            };
            drop(guard);
            (path, crate::worktree::find_git_bin()?)
        };

        if !worktree_path.exists() {
            return Ok(None);
        }

        let _ = tokio::process::Command::new(&git_bin)
            .args(["-C", &worktree_path.to_string_lossy(), "add", "-N", "."])
            .output()
            .await;

        let out = tokio::process::Command::new(&git_bin)
            .args(["-C", &worktree_path.to_string_lossy(), "diff", "HEAD"])
            .output()
            .await
            .map_err(|e| HolodeckError::Worktree(format!("Failed to run git diff: {e}")))?;

        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        if s.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(s))
        }
    }

    /// Lists all active stateful worktree sessions.
    pub async fn list_sessions(&self) -> Vec<WorktreeSessionInfo> {
        let guard = self.sessions.lock().await;
        let mut list: Vec<WorktreeSessionInfo> = guard.values().map(|s| s.info.clone()).collect();
        drop(guard);
        list.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        list
    }

    /// Captures final diff and removes the detached worktree cleanly.
    pub async fn destroy_session(&self, session_id: &str) -> Result<WorktreeSessionDestroyResult> {
        let mut managed = {
            let mut guard = self.sessions.lock().await;
            guard.remove(session_id).ok_or_else(|| {
                HolodeckError::InvalidConfig(format!(
                    "Unknown Holodeck worktree session '{session_id}'"
                ))
            })?
        };

        let final_diff = managed.worktree.cleanup().await?;
        Ok(WorktreeSessionDestroyResult {
            session_id: managed.info.session_id,
            final_diff,
            exec_count: managed.info.exec_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_stateful_worktree_session_multi_step_lifecycle(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo)?;

        for args in [
            vec!["init"],
            vec!["config", "user.email", "test@isolinear.local"],
            vec!["config", "user.name", "ISOLinear Test"],
        ] {
            let status = tokio::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .await?;
            assert!(status.success());
        }

        std::fs::write(repo.join("notes.txt"), "initial\n")?;
        let add = tokio::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["add", "."])
            .status()
            .await?;
        assert!(add.success());
        let commit = tokio::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["commit", "-m", "init"])
            .status()
            .await?;
        assert!(commit.success());

        let mgr = WorktreeSessionManager::new();
        let info = mgr.create_session(repo.clone(), None).await?;
        assert_eq!(mgr.list_sessions().await.len(), 1);

        // Simulate multi-step edits directly in the session worktree (works even without bwrap in Nix check sandbox)
        let wt_file = PathBuf::from(&info.worktree_path).join("notes.txt");
        std::fs::write(&wt_file, "initial\nstep-1\n")?;
        let diff1 = mgr.diff_session(&info.session_id).await?;
        assert!(diff1.as_deref().is_some_and(|d| d.contains("+step-1")));

        std::fs::write(&wt_file, "initial\nstep-1\nstep-2\n")?;
        let destroyed = mgr.destroy_session(&info.session_id).await?;
        assert!(destroyed
            .final_diff
            .as_deref()
            .is_some_and(|d| d.contains("+step-2")));
        assert_eq!(mgr.list_sessions().await, Vec::new());

        // Host repository remains completely untouched
        assert_eq!(
            std::fs::read_to_string(repo.join("notes.txt"))?,
            "initial\n"
        );
        Ok(())
    }
}
