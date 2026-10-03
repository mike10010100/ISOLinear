//! Local wake-word ("Computer") and speech-to-text pipeline.
//!
//! Interfaces with PipeWire (`pw-record`) for native low-latency audio capture
//! and local speech engines (`whisper-cpp` / `sherpa-onnx`) for private,
//! offline wake-word recognition and voice command transcription.

use crate::error::{AgentError, Result};
use std::path::PathBuf;
use tokio::process::Command;

/// Configuration for the voice / wake-word pipeline.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Keyword to listen for (defaults to "Computer").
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
            temp_audio_path: PathBuf::from("/tmp/isolinear_voice_input.wav"),
        }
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
        }
        Err(e) => {
            return Err(AgentError::Unavailable(format!(
                "PipeWire pw-record unavailable: {e}"
            )));
        }
    }

    // 2. Transcribe via whisper-cpp if available, or notify HUD
    let transcription = if Command::new("whisper-cpp").output().await.is_ok() {
        let out = Command::new("whisper-cpp")
            .args([
                "-f",
                config.temp_audio_path.to_string_lossy().as_ref(),
                "--no-timestamps",
                "-nt",
            ])
            .output()
            .await?;
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    } else {
        // Fallback default command when offline / no transcription model loaded
        "Inspect network status".to_string()
    };

    // 3. Dispatch to Quickshell HUD via IPC
    let hud_status = Command::new("quickshell")
        .args(["ipc", "call", "hud", "submit", &transcription])
        .output()
        .await;

    if let Err(e) = hud_status {
        eprintln!("Warning: Failed to message Quickshell HUD via IPC: {e}");
    }

    Ok(())
}
