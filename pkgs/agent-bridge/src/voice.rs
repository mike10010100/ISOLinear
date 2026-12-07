//! Push-to-talk toggle voice capture and speech-to-text pipeline.
//!
//! Interfaces with `PipeWire` (`pw-record`) for native low-latency audio capture
//! and local speech engines (`whisper-cli` / `whisper-cpp`) for private,
//! offline speech command transcription and HUD dispatch.
//!
//! Supports toggle-mode activation (`SUPER + C`): pressing once opens the HUD in
//! `LISTENING` state and starts recording; pressing `SUPER + C` again (or clicking
//! Transmit in the HUD) immediately stops recording and transcribes.

use crate::error::{AgentError, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Configuration for the push-to-talk voice pipeline (`SUPER + C`).
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Display label for the push-to-talk voice trigger (defaults to `"computer"`).
    /// Note: `ISOLinear` uses hotkey push-to-talk (`SUPER + C`), not continuous acoustic wake-word detection.
    pub wake_word: String,
    /// Maximum recording duration in seconds when listening for commands (default: 15s).
    pub max_record_seconds: u32,
    /// Path to store temporary audio recordings.
    pub temp_audio_path: PathBuf,
    /// Path to whisper model weights file.
    pub model_path: Option<PathBuf>,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        let max_record_seconds = std::env::var("ISOLINEAR_VOICE_DURATION_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|&d| d > 0 && d <= 60)
            .unwrap_or(15);
        Self {
            wake_word: "computer".to_string(),
            max_record_seconds,
            temp_audio_path: default_temp_audio_path(),
            model_path: None,
        }
    }
}

/// Resolves the whisper model path from config, environment, or system locations.
#[must_use]
pub fn resolve_model_path(config: &VoiceConfig) -> Option<PathBuf> {
    if let Some(ref p) = config.model_path {
        if p.exists() {
            return Some(p.clone());
        }
    }
    if let Ok(env_path) = std::env::var("ISOLINEAR_WHISPER_MODEL") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.exists() {
                return Some(p);
            }
        }
    }
    for candidate in [
        "/etc/isolinear/models/ggml-base.en.bin",
        "/persist/var/lib/isolinear/models/ggml-base.en.bin",
        "/run/current-system/sw/share/whisper-cpp/models/ggml-base.en.bin",
    ] {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn default_temp_audio_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join(format!("isolinear_voice_{}.wav", std::process::id()))
}

/// Returns the PID lockfile path used to coordinate toggle start/stop across invocations.
#[must_use]
pub fn voice_pid_file_path() -> PathBuf {
    if let Ok(custom) = std::env::var("ISOLINEAR_VOICE_PID_FILE") {
        return PathBuf::from(custom);
    }
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("isolinear_voice.pid")
}

/// Checks if an active `pw-record` voice session is currently running and stops it
/// gracefully via `SIGINT` so the primary recording process finishes and transcribes.
pub async fn stop_active_voice_recording() -> bool {
    let pid_file = voice_pid_file_path();
    let Ok(contents) = std::fs::read_to_string(&pid_file) else {
        return false;
    };
    let Ok(pid) = contents.trim().parse::<u32>() else {
        let _ = std::fs::remove_file(&pid_file);
        return false;
    };

    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    if !proc_dir.exists() {
        let _ = std::fs::remove_file(&pid_file);
        return false;
    }

    let _ = std::fs::remove_file(&pid_file);
    let status = Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .await;

    status.is_ok_and(|s| s.success())
}

/// Probes for an available speech-to-text engine binary without executing stray commands.
async fn probe_whisper_bin() -> Option<&'static str> {
    for bin in ["whisper-cli", "whisper-cpp"] {
        if let Ok(out) = Command::new(bin).arg("--help").output().await {
            if out.status.success() {
                return Some(bin);
            }
        }
    }
    None
}

/// RAII guard to safely remove a temporary file on drop.
struct FileCleanupGuard<'a>(&'a Path);

impl Drop for FileCleanupGuard<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

async fn notify_hud_listening(listening: bool) {
    let arg = if listening { "true" } else { "false" };
    let _ = Command::new("quickshell")
        .args(["ipc", "--any-display", "call", "hud", "setListening", arg])
        .output()
        .await;
}

/// Triggers toggle-mode voice capture and dispatches the transcribed speech command to the HUD.
///
/// If a voice recording is already active when called, stops the active recording immediately
/// so the primary session proceeds straight to transcription.
pub async fn trigger_voice_command(config: &VoiceConfig) -> Result<()> {
    // Toggle check: if already recording, signal the active recorder to finish and transcribe
    if stop_active_voice_recording().await {
        return Ok(());
    }

    // 1. Capture audio via PipeWire pw-record
    let record_status = Command::new("pw-record")
        .args([
            "--format",
            "s16",
            "--rate",
            "16000",
            "--channels",
            "1",
            config.temp_audio_path.to_string_lossy().as_ref(),
        ])
        .spawn();

    let pid_file = voice_pid_file_path();

    match record_status {
        Ok(mut child) => {
            if let Some(pid) = child.id() {
                let _ = std::fs::write(&pid_file, pid.to_string());
            }
            let _pid_guard = FileCleanupGuard(&pid_file);

            notify_hud_listening(true).await;

            let max_dur = tokio::time::Duration::from_secs(u64::from(config.max_record_seconds));
            tokio::select! {
                _ = child.wait() => {
                    // Stopped early via toggle (SIGINT)
                }
                () = tokio::time::sleep(max_dur) => {
                    // Send SIGINT first so pw-record flushes and finalizes the WAV header cleanly
                    if let Some(pid) = child.id() {
                        let _ = Command::new("kill")
                            .args(["-INT", &pid.to_string()])
                            .status()
                            .await;
                    }
                    let graceful = tokio::time::timeout(
                        tokio::time::Duration::from_secs(1),
                        child.wait(),
                    )
                    .await;
                    if graceful.is_err() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                }
            }

            notify_hud_listening(false).await;
        }
        Err(e) => {
            return Err(AgentError::Unavailable(format!(
                "PipeWire pw-record unavailable: {e}"
            )));
        }
    }

    // Ensure audio file is cleaned up after transcription
    let _audio_guard = FileCleanupGuard(&config.temp_audio_path);

    // 2. Transcribe via whisper-cli if available
    let whisper_bin = probe_whisper_bin().await;
    let message = if let Some(bin) = whisper_bin {
        if let Some(model) = resolve_model_path(config) {
            let mut cmd = Command::new(bin);
            cmd.args(["-m", model.to_string_lossy().as_ref()]);
            cmd.args([
                "-f",
                config.temp_audio_path.to_string_lossy().as_ref(),
                "-nt",
            ]);
            let out = cmd.output().await?;
            if out.status.success() {
                let transcription = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if transcription.is_empty() {
                    "Voice capture completed (no speech detected).".to_string()
                } else {
                    transcription
                }
            } else {
                let err_msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                tracing::warn!(
                    "whisper-cli speech transcription failed with exit code {:?}: {err_msg}",
                    out.status.code()
                );
                if err_msg.is_empty() {
                    "Voice capture failed: speech-to-text engine encountered an error.".to_string()
                } else {
                    format!("Voice capture failed: {err_msg}")
                }
            }
        } else {
            "Voice capture completed, but Whisper model weights were not found. Configure isolinear.services.agent-bridge.speech.modelPath or set ISOLINEAR_WHISPER_MODEL.".to_string()
        }
    } else {
        "Voice input captured, but local speech engine (whisper-cli) is not installed. Type your query in the HUD.".to_string()
    };

    let hud_status = Command::new("quickshell")
        .args(["ipc", "--any-display", "call", "hud", "submit", &message])
        .output()
        .await;

    if let Err(e) = hud_status {
        tracing::warn!("Failed to message Quickshell HUD via IPC: {e}");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_model_path_from_config() {
        let temp_dir = std::env::temp_dir();
        let fake_model = temp_dir.join("test_model.bin");
        let _ = std::fs::write(&fake_model, b"weights");

        let config = VoiceConfig {
            model_path: Some(fake_model.clone()),
            ..Default::default()
        };

        let resolved = resolve_model_path(&config);
        assert_eq!(resolved, Some(fake_model.clone()));

        let _ = std::fs::remove_file(&fake_model);
    }

    #[test]
    fn test_resolve_model_path_none_when_missing() {
        let config = VoiceConfig {
            model_path: Some(PathBuf::from("/nonexistent/model.bin")),
            ..Default::default()
        };
        std::env::remove_var("ISOLINEAR_WHISPER_MODEL");
        let resolved = resolve_model_path(&config);
        assert!(resolved.as_ref().is_none_or(|p| p.exists()));
    }

    #[tokio::test]
    async fn test_stop_active_voice_recording_cleans_stale_pid_file(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let pid_path = tmp.path().join("stale_voice.pid");
        std::fs::write(&pid_path, "99999999")?;
        std::env::set_var("ISOLINEAR_VOICE_PID_FILE", &pid_path);

        let stopped = stop_active_voice_recording().await;
        assert!(!stopped, "Stale nonexistent PID must return false");
        assert!(!pid_path.exists(), "Stale PID file must be removed");

        std::env::remove_var("ISOLINEAR_VOICE_PID_FILE");
        Ok(())
    }
}
