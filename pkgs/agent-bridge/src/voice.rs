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
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            wake_word: "computer".to_string(),
            max_record_seconds: 5,
            temp_audio_path: default_temp_audio_path(),
        }
    }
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
    let transcription = if let Some(bin) = whisper_bin {
        let out = Command::new(bin)
            .args([
                "-f",
                config.temp_audio_path.to_string_lossy().as_ref(),
                "-nt",
            ])
            .output()
            .await?;
        if out.status.success() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // 3. Dispatch to Quickshell HUD via IPC
    let message = if transcription.is_empty() {
        if whisper_bin.is_none() {
            "Voice input captured, but local speech engine (whisper-cli) is not installed. Type your query in the HUD.".to_string()
        } else {
            "Voice capture completed (no speech detected).".to_string()
        }
    } else {
        transcription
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
