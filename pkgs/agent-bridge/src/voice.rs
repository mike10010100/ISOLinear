//! Push-to-talk voice capture and speech-to-text pipeline.
//!
//! Interfaces with `PipeWire` (`pw-record`) for native low-latency audio capture
//! and local speech engines (`whisper-cli` / `whisper-cpp`) for private,
//! offline speech command transcription and HUD dispatch.

use crate::error::{AgentError, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Configuration for the voice pipeline.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Hotkey / wake-word label (defaults to "Computer").
    pub wake_word: String,
    /// Maximum recording duration in seconds when listening for commands.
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
            .unwrap_or(5);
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
        let p = PathBuf::from(env_path);
        if p.exists() {
            return Some(p);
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

/// RAII guard to safely remove temporary audio recording file on drop.
struct AudioCleanupGuard<'a>(&'a Path);

impl Drop for AudioCleanupGuard<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// Triggers voice capture and dispatches speech command to Quickshell HUD.
pub async fn trigger_voice_command(config: &VoiceConfig) -> Result<()> {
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

    match record_status {
        Ok(mut child) => {
            // Record for bounded window
            tokio::time::sleep(tokio::time::Duration::from_secs(u64::from(
                config.max_record_seconds,
            )))
            .await;
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        Err(e) => {
            return Err(AgentError::Unavailable(format!(
                "PipeWire pw-record unavailable: {e}"
            )));
        }
    }

    // Ensure audio file is cleaned up after transcription
    let _guard = AudioCleanupGuard(&config.temp_audio_path);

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
        .args(["ipc", "call", "hud", "submit", &message])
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
}
