//! Stateful Multi-Turn Session Memory for the Ambient HUD (`SessionStore`).
//!
//! Persists recent conversational turns, active entity context (`last_unit`,
//! `last_repo`), and pending proposal identifiers across invocations of
//! `isolinear-agent` so follow-up commands (*"Show me its logs"*, *"Restart it"*,
//! *"Computer, engage"*) resolve naturally.

use crate::error::Result;
use crate::llm::ChatMessage;
use crate::proposal::now_epoch_secs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Maximum number of non-system messages retained in session history.
const MAX_SESSION_MESSAGES: usize = 12;

/// Default time-to-live for an idle session in seconds (24 hours, surviving reboots/upgrades).
const SESSION_TTL_SECS: u64 = 86_400;

/// Resolves the durable user state directory for `isolinear-agent` (`~/.local/state/isolinear`),
/// persisted across boots by Impermanence (`modules/core/impermanence.nix`).
///
/// Priority order:
/// 1. `$XDG_STATE_HOME/isolinear` (if `$XDG_STATE_HOME` is set and writable)
/// 2. `$HOME/.local/state/isolinear` (if `$HOME` is set, not `/homeless-shelter`, and writable)
/// 3. `/persist/var/lib/isolinear` or `/var/lib/isolinear` (if writable)
/// 4. `$XDG_RUNTIME_DIR/isolinear` or `std::env::temp_dir().join("isolinear")`
#[must_use]
pub fn default_state_dir() -> PathBuf {
    if let Some(xdg_state) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(xdg_state).join("isolinear");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }

    if let Some(home) =
        std::env::var_os("HOME").filter(|v| !v.is_empty() && v != "/homeless-shelter")
    {
        let dir = PathBuf::from(home).join(".local/state/isolinear");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }

    for candidate in ["/persist/var/lib/isolinear", "/var/lib/isolinear"] {
        let dir = Path::new(candidate);
        if dir.is_dir() && std::fs::create_dir_all(dir.join("proposals")).is_ok() {
            return dir.to_path_buf();
        }
    }

    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = base.join("isolinear");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Persistent multi-turn session state for `isolinear-agent`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionState {
    /// Unix epoch timestamp of the most recent interaction.
    pub updated_at: u64,
    /// Rolling buffer of user and assistant messages.
    pub messages: Vec<ChatMessage>,
    /// Most recently inspected or referenced systemd unit (e.g. `nginx.service`).
    pub last_unit: Option<String>,
    /// Most recently inspected or referenced Git repository path.
    pub last_repo: Option<String>,
    /// Most recently staged proposal ID (e.g. `prop-ollama-rocm`).
    pub last_proposal_id: Option<String>,
    /// Most recently staged action identifier (`apply_system_change` or `apply_git_patch`).
    pub last_action: Option<String>,
}

/// Resolved follow-up intent from conversational context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpIntent {
    /// Inspect journal logs for the previously referenced systemd unit.
    UnitLogs(String),
    /// Restart the previously referenced systemd unit.
    RestartUnit(String),
    /// Execute/engage the previously staged proposal card.
    ApplyProposal {
        /// Action identifier (`apply_system_change` or `apply_git_patch`).
        action: String,
        /// Optional target path or identifier.
        target: Option<String>,
    },
    /// Atomically reverse the most recently applied proposal from the Time-Travel Execution Ledger.
    UndoLastProposal {
        /// Optional specific ledger ID or proposal ID to revert.
        target_id: Option<String>,
    },
}

/// Manages reading and writing `SessionState` in the durable user state directory (`~/.local/state/isolinear`).
#[derive(Debug, Clone)]
pub struct SessionStore {
    file_path: PathBuf,
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionStore {
    /// Creates a `SessionStore` using `$ISOLINEAR_SESSION_FILE` or `~/.local/state/isolinear/session.json`.
    #[must_use]
    pub fn new() -> Self {
        let file_path = std::env::var("ISOLINEAR_SESSION_FILE")
            .map_or_else(|_| default_state_dir().join("session.json"), PathBuf::from);
        Self { file_path }
    }

    /// Creates a `SessionStore` backed by an explicit file path.
    #[must_use]
    pub fn with_path(file_path: impl Into<PathBuf>) -> Self {
        Self {
            file_path: file_path.into(),
        }
    }

    /// Returns the underlying session file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.file_path
    }

    /// Loads the active `SessionState`, returning a fresh state if missing or expired.
    #[must_use]
    pub fn load(&self) -> SessionState {
        let Ok(bytes) = std::fs::read(&self.file_path) else {
            return SessionState::default();
        };
        let Ok(state) = serde_json::from_slice::<SessionState>(&bytes) else {
            return SessionState::default();
        };
        let now = now_epoch_secs();
        if state.updated_at > 0 && now.saturating_sub(state.updated_at) > SESSION_TTL_SECS {
            return SessionState::default();
        }
        state
    }

    /// Saves the updated `SessionState` to disk, trimming message history to `MAX_SESSION_MESSAGES`.
    pub fn save(&self, state: &mut SessionState) -> Result<()> {
        state.updated_at = now_epoch_secs();
        if state.messages.len() > MAX_SESSION_MESSAGES {
            let excess = state.messages.len() - MAX_SESSION_MESSAGES;
            state.messages.drain(0..excess);
        }
        if let Some(parent) = self.file_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(state)?;
        std::fs::write(&self.file_path, bytes)?;
        Ok(())
    }

    /// Records a completed user/assistant turn into the session.
    pub fn record_turn(
        &self,
        user_prompt: &str,
        assistant_reply: &str,
        unit: Option<&str>,
        proposal_action: Option<(&str, &str)>,
    ) -> Result<()> {
        let mut state = self.load();
        state.messages.push(ChatMessage::user(user_prompt));
        if !assistant_reply.trim().is_empty() {
            state
                .messages
                .push(ChatMessage::assistant(assistant_reply, None));
        }
        if let Some(u) = unit {
            state.last_unit = Some(u.to_string());
        }
        if let Some((prop_id, action)) = proposal_action {
            state.last_proposal_id = Some(prop_id.to_string());
            state.last_action = Some(action.to_string());
        }
        self.save(&mut state)
    }

    /// Clears the persisted session file.
    pub fn clear(&self) -> Result<()> {
        if self.file_path.exists() {
            std::fs::remove_file(&self.file_path)?;
        }
        Ok(())
    }
}

/// Evaluates whether a prompt is a contextual follow-up referencing prior session state.
#[must_use]
pub fn resolve_followup_intent(prompt: &str, state: &SessionState) -> Option<FollowUpIntent> {
    let lower = prompt
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .trim()
        .to_lowercase();

    // 1. Check for Star Trek Time-Travel / Undo triggers ("Computer, undo that", "Revert that patch", "Roll back")
    let is_undo = lower == "undo"
        || lower == "undo it"
        || lower == "undo that"
        || lower == "computer, undo"
        || lower == "computer undo"
        || lower == "computer, undo that"
        || lower == "computer undo that"
        || lower == "computer, undo last change"
        || lower == "undo last change"
        || lower == "undo the last change"
        || lower == "revert that"
        || lower == "revert it"
        || lower == "revert that patch"
        || lower == "revert the patch"
        || lower == "computer, revert that"
        || lower == "roll back"
        || lower == "rollback"
        || lower == "roll back that change"
        || lower == "computer, roll back";

    if is_undo {
        return Some(FollowUpIntent::UndoLastProposal { target_id: None });
    }

    // 2. Check for Star Trek approval / execution triggers ("Computer, engage", "Make it so", "Apply it")
    let is_engage = lower == "engage"
        || lower == "computer, engage"
        || lower == "computer engage"
        || lower == "make it so"
        || lower == "computer, make it so"
        || lower == "apply it"
        || lower == "apply that"
        || lower == "apply the patch"
        || lower == "apply proposal"
        || lower == "confirm and apply";

    if is_engage {
        if let Some(ref action) = state.last_action {
            return Some(FollowUpIntent::ApplyProposal {
                action: action.clone(),
                target: state.last_repo.clone(),
            });
        }
    }

    // 3. Check for pronoun references to `last_unit` ("show its logs", "restart it")
    let has_pronoun = lower.contains(" its ")
        || lower.starts_with("its ")
        || lower.ends_with(" it")
        || lower.contains(" it ")
        || lower.contains("that unit")
        || lower.contains("that service");

    if has_pronoun {
        if let Some(ref unit) = state.last_unit {
            if lower.contains("log") || lower.contains("journal") {
                return Some(FollowUpIntent::UnitLogs(unit.clone()));
            }
            if lower.contains("restart") || lower.contains("reload") {
                return Some(FollowUpIntent::RestartUnit(unit.clone()));
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_store_roundtrip_and_followup(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let store = SessionStore::with_path(tmp.path().join("session.json"));

        store.record_turn(
            "Check status of nginx.service",
            "nginx.service is active",
            Some("nginx.service"),
            Some(("prop-ollama-rocm", "apply_system_change")),
        )?;

        let loaded = store.load();
        assert_eq!(loaded.last_unit.as_deref(), Some("nginx.service"));
        assert_eq!(loaded.messages.len(), 2);

        let logs_intent = resolve_followup_intent("Show me its logs", &loaded);
        assert_eq!(
            logs_intent,
            Some(FollowUpIntent::UnitLogs("nginx.service".to_string()))
        );

        let restart_intent = resolve_followup_intent("Restart it", &loaded);
        assert_eq!(
            restart_intent,
            Some(FollowUpIntent::RestartUnit("nginx.service".to_string()))
        );

        let engage_intent = resolve_followup_intent("Computer, engage", &loaded);
        assert_eq!(
            engage_intent,
            Some(FollowUpIntent::ApplyProposal {
                action: "apply_system_change".to_string(),
                target: None,
            })
        );

        let undo_intent = resolve_followup_intent("Computer, undo that!", &loaded);
        assert_eq!(
            undo_intent,
            Some(FollowUpIntent::UndoLastProposal { target_id: None })
        );

        store.clear()?;
        assert_eq!(store.load().messages.len(), 0);
        Ok(())
    }
}
