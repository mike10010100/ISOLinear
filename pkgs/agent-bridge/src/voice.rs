//! Real-time Ship's Computer voice pipeline and offline TTS.
//!
//! Supports push-to-talk capture, hands-free energy-based VAD with optional
//! `"Computer"` wake-word gating, and offline neural/local TTS (`piper-tts` /
//! `espeak-ng`) with mid-flight interruption over `PipeWire`.

use crate::error::{AgentError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Maximum sanitized character length spoken in a single TTS response.
pub const MAX_SPOKEN_CHARS: usize = 420;

/// Configuration for the push-to-talk and hands-free voice capture pipeline.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Wake-word prefix label used in hands-free mode (defaults to `"computer"`).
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
        let wake_word = std::env::var("ISOLINEAR_WAKE_WORD")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "computer".to_string());
        Self {
            wake_word,
            max_record_seconds,
            temp_audio_path: default_temp_audio_path("voice"),
            model_path: None,
        }
    }
}

/// Configuration for hands-free energy-based Voice Activity Detection (VAD).
#[derive(Debug, Clone)]
pub struct VadConfig {
    /// Rolling `pw-record` capture slice length in milliseconds (default: `1500`).
    pub chunk_ms: u64,
    /// Normalized 16-bit PCM RMS threshold in `0.0..=1.0` above which audio counts as speech (default: `0.025`).
    pub speech_threshold: f32,
    /// Number of consecutive silent chunks after speech before finalizing transcription (default: `1`).
    pub trailing_silence_chunks: usize,
    /// Maximum number of chunks buffered for a single utterance (default: `8`).
    pub max_utterance_chunks: usize,
    /// Optional wake-word prefix required to trigger dispatch (e.g. `Some("computer")`).
    pub wake_word: Option<String>,
    /// Optional bound on utterances processed before exiting (`None` runs until stopped).
    pub max_utterances: Option<usize>,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            chunk_ms: 1500,
            speech_threshold: 0.025,
            trailing_silence_chunks: 1,
            max_utterance_chunks: 8,
            wake_word: Some("computer".to_string()),
            max_utterances: None,
        }
    }
}

/// Configuration for offline neural/local Text-to-Speech (TTS).
#[derive(Debug, Clone)]
pub struct TtsConfig {
    /// Optional path to a `piper` `.onnx` neural voice model.
    pub voice_model: Option<PathBuf>,
    /// Speech rate in words-per-minute for `espeak-ng` fallback (default: `175`).
    pub rate_wpm: u32,
    /// Whether to play synthesized audio immediately via `pw-play` / `aplay` (default: `true`).
    pub play_audio: bool,
    /// Optional destination path to preserve the synthesized WAV file.
    pub output_wav: Option<PathBuf>,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            voice_model: None,
            rate_wpm: 175,
            play_audio: true,
            output_wav: None,
        }
    }
}

/// Structured outcome returned by [`speak_response`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeakOutcome {
    /// Speech synthesis engine used (`"piper"`, `"espeak-ng"`, or `"none"`).
    pub engine: String,
    /// Sanitized plain-text prose passed to the speech synthesizer.
    pub spoken_text: String,
    /// Synthesized WAV payload size in bytes.
    pub wav_bytes: usize,
    /// Estimated WAV audio duration in milliseconds.
    pub duration_ms: u64,
    /// Whether audio playback was started through `PipeWire` / ALSA.
    pub played: bool,
    /// Whether playback was interrupted mid-flight by the operator.
    pub interrupted: bool,
    /// Saved WAV path if `output_wav` was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_wav: Option<String>,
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

/// Resolves an optional `piper` `.onnx` neural TTS voice model path.
#[must_use]
pub fn resolve_tts_model_path(config: &TtsConfig) -> Option<PathBuf> {
    if let Some(ref p) = config.voice_model {
        if p.exists() {
            return Some(p.clone());
        }
    }
    if let Ok(env_path) = std::env::var("ISOLINEAR_TTS_MODEL") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.exists() {
                return Some(p);
            }
        }
    }
    for candidate in [
        "/etc/isolinear/models/tts/voice.onnx",
        "/persist/var/lib/isolinear/models/tts/voice.onnx",
    ] {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn default_temp_audio_path(tag: &str) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join(format!("isolinear_{tag}_{}.wav", std::process::id()))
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

/// Returns the PID lockfile path tracking active TTS playback for instant interruption.
#[must_use]
pub fn tts_pid_file_path() -> PathBuf {
    if let Ok(custom) = std::env::var("ISOLINEAR_TTS_PID_FILE") {
        return PathBuf::from(custom);
    }
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("isolinear_tts.pid")
}

/// Returns the PID lockfile path tracking an active hands-free VAD listener loop.
#[must_use]
pub fn vad_pid_file_path() -> PathBuf {
    if let Ok(custom) = std::env::var("ISOLINEAR_VAD_PID_FILE") {
        return PathBuf::from(custom);
    }
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("isolinear_vad.pid")
}

async fn signal_pid_file(pid_file: &Path, signal_flag: &str) -> bool {
    let Ok(contents) = std::fs::read_to_string(pid_file) else {
        return false;
    };
    let Ok(pid) = contents.trim().parse::<u32>() else {
        let _ = std::fs::remove_file(pid_file);
        return false;
    };

    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    if !proc_dir.exists() {
        let _ = std::fs::remove_file(pid_file);
        return false;
    }

    let _ = std::fs::remove_file(pid_file);
    let status = Command::new("kill")
        .args([signal_flag, &pid.to_string()])
        .output()
        .await;

    status.is_ok_and(|o| o.status.success())
}

/// Checks if an active `pw-record` voice session is currently running and stops it
/// gracefully via `SIGINT` so the primary recording process finishes and transcribes.
pub async fn stop_active_voice_recording() -> bool {
    let pid_file = voice_pid_file_path();
    signal_pid_file(&pid_file, "-INT").await
}

/// Immediately interrupts any active TTS audio playback (`pw-play` / `aplay`) and clears the HUD speaking state.
pub async fn stop_active_tts() -> bool {
    let pid_file = tts_pid_file_path();
    let stopped = signal_pid_file(&pid_file, "-TERM").await;
    if stopped {
        notify_hud_speaking(false).await;
    }
    stopped
}

/// Stops an active hands-free VAD voice listener loop if one is running.
pub async fn stop_hands_free_listener() -> bool {
    let pid_file = vad_pid_file_path();
    let stopped = signal_pid_file(&pid_file, "-TERM").await;
    if stopped {
        notify_hud_hands_free(false).await;
        notify_hud_listening(false).await;
    }
    stopped
}

/// Strips markdown syntax, code fences, and verbose formatting into crisp spoken prose.
#[must_use]
pub fn sanitize_text_for_speech(markdown: &str) -> String {
    let mut cleaned_lines: Vec<String> = Vec::new();
    let mut in_code_fence = false;

    for raw_line in markdown.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || trimmed.is_empty() {
            continue;
        }
        // Skip markdown horizontal rules and table separator rows
        if trimmed
            .chars()
            .all(|c| matches!(c, '-' | '=' | '|' | ':' | ' '))
        {
            continue;
        }

        // Strip heading hashes and bullet prefixes
        let mut line = trimmed
            .trim_start_matches('#')
            .trim()
            .trim_start_matches("* ")
            .trim_start_matches("- ")
            .trim_start_matches("• ")
            .trim()
            .to_string();

        // Replace markdown links `[label](url)` with `label`
        line = strip_markdown_links(&line);

        // Strip formatting characters and decorative icons
        let mut stripped = String::with_capacity(line.len());
        for ch in line.chars() {
            if matches!(ch, '`' | '*' | '_' | '~' | '>' | '|') {
                continue;
            }
            if ch.is_ascii_alphanumeric()
                || ch.is_ascii_whitespace()
                || matches!(
                    ch,
                    '.' | ',' | '!' | '?' | ':' | ';' | '-' | '\'' | '%' | '/' | '(' | ')'
                )
            {
                stripped.push(ch);
            } else {
                stripped.push(' ');
            }
        }

        let collapsed: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            cleaned_lines.push(collapsed);
        }
    }

    let joined = cleaned_lines
        .join(". ")
        .replace("..", ".")
        .replace(":.", ":");
    let normalized: String = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= MAX_SPOKEN_CHARS {
        return normalized;
    }

    let truncated: String = normalized.chars().take(MAX_SPOKEN_CHARS).collect();
    if let Some(last_period) = truncated.rfind(['.', '!', '?']) {
        if last_period > MAX_SPOKEN_CHARS / 2 {
            return truncated[..=last_period].trim().to_string();
        }
    }
    truncated.trim().to_string()
}

fn strip_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open_bracket) = rest.find('[') {
        out.push_str(&rest[..open_bracket]);
        let after_open = &rest[open_bracket + 1..];
        if let Some(close_bracket) = after_open.find("](") {
            let label = &after_open[..close_bracket];
            let after_mid = &after_open[close_bracket + 2..];
            if let Some(close_paren) = after_mid.find(')') {
                out.push_str(label);
                rest = &after_mid[close_paren + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

/// Extracts the raw 16-bit PCM `data` chunk payload and sample rate from a RIFF/WAVE buffer.
#[must_use]
pub fn extract_wav_pcm16_payload(wav_bytes: &[u8]) -> Option<(u32, &[u8])> {
    if wav_bytes.len() < 44 {
        return None;
    }
    if wav_bytes.get(0..4) != Some(b"RIFF") || wav_bytes.get(8..12) != Some(b"WAVE") {
        return None;
    }

    let mut sample_rate: u32 = 16_000;
    let mut offset: usize = 12;

    while offset.saturating_add(8) <= wav_bytes.len() {
        let chunk_id = wav_bytes.get(offset..offset + 4)?;
        let size_bytes: [u8; 4] = wav_bytes.get(offset + 4..offset + 8)?.try_into().ok()?;
        let chunk_size = u32::from_le_bytes(size_bytes) as usize;
        let data_start = offset + 8;
        let data_end = data_start.saturating_add(chunk_size).min(wav_bytes.len());

        if chunk_id == b"fmt " && data_end.saturating_sub(data_start) >= 16 {
            let sr_bytes: [u8; 4] = wav_bytes
                .get(data_start + 4..data_start + 8)?
                .try_into()
                .ok()?;
            let parsed_sr = u32::from_le_bytes(sr_bytes);
            if parsed_sr > 0 {
                sample_rate = parsed_sr;
            }
        } else if chunk_id == b"data" {
            let payload = wav_bytes.get(data_start..data_end)?;
            return Some((sample_rate, payload));
        }

        // RIFF chunks are padded to even byte boundaries
        let padded = chunk_size.saturating_add(chunk_size % 2);
        offset = data_start.saturating_add(padded);
    }

    None
}

/// Computes the normalized RMS amplitude (`0.0..=1.0`) of a 16-bit signed LE PCM WAV buffer.
#[must_use]
pub fn compute_wav_rms_i16(wav_bytes: &[u8]) -> Option<f32> {
    let (_, pcm) = extract_wav_pcm16_payload(wav_bytes)?;
    let sample_count = pcm.len() / 2;
    if sample_count == 0 {
        return Some(0.0);
    }

    let mut sum_sq: f64 = 0.0;
    for chunk in pcm.as_chunks::<2>().0 {
        let sample = i16::from_le_bytes(*chunk);
        let norm = f64::from(sample) / 32_768.0;
        sum_sq = norm.mul_add(norm, sum_sq);
    }

    #[allow(clippy::cast_precision_loss)]
    let mean_sq = sum_sq / (sample_count as f64);
    #[allow(clippy::cast_possible_truncation)]
    let rms = mean_sq.sqrt() as f32;
    Some(rms.clamp(0.0, 1.0))
}

/// Computes the duration in milliseconds of a mono 16-bit PCM WAV buffer.
#[must_use]
pub fn wav_duration_ms(wav_bytes: &[u8]) -> u64 {
    let Some((sample_rate, pcm)) = extract_wav_pcm16_payload(wav_bytes) else {
        return 0;
    };
    if sample_rate == 0 {
        return 0;
    }
    let samples = (pcm.len() / 2) as u64;
    samples.saturating_mul(1000) / u64::from(sample_rate)
}

/// Encodes mono 16-bit signed LE PCM samples into a standard RIFF/WAVE file byte vector.
#[must_use]
pub fn write_pcm16_wav(pcm_bytes: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = u32::try_from(pcm_bytes.len()).unwrap_or(u32::MAX);
    let riff_size = 36u32.saturating_add(data_len);
    let byte_rate = sample_rate.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + pcm_bytes.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm_bytes);
    out
}

/// Extracts an operator command when a transcript begins with the configured wake word
/// (e.g., `"Computer, turn down brightness"` -> `Some("turn down brightness")`).
///
/// Returns `None` if the wake word is absent or no command follows it.
#[must_use]
pub fn extract_wake_word_command(transcript: &str, wake_word: &str) -> Option<String> {
    let wake = wake_word.trim().to_ascii_lowercase();
    if wake.is_empty() {
        let trimmed = transcript.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }

    let cleaned = transcript
        .trim()
        .trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    let lower = cleaned.to_ascii_lowercase();

    // Support optional polite prefix ("hey computer, ...", "okay computer ...")
    let after_polite = ["hey ", "okay ", "ok "]
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))
        .map_or(cleaned, |rest| &cleaned[cleaned.len() - rest.len()..]);

    let after_polite_lower = after_polite.to_ascii_lowercase();
    if !after_polite_lower.starts_with(&wake) {
        return None;
    }

    let remainder = after_polite.get(wake.len()..)?;
    // Require word boundary after wake word (e.g. "computers" must not match "computer")
    if remainder
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }

    let command = remainder
        .trim_start_matches([' ', ',', ':', ';', '-', '.', '!', '?'])
        .trim();
    if command.is_empty() {
        return None;
    }
    Some(command.to_string())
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

async fn probe_piper_bin() -> Option<&'static str> {
    for bin in ["piper", "piper-tts"] {
        if let Ok(out) = Command::new(bin).arg("--help").output().await {
            if out.status.success() {
                return Some(bin);
            }
        }
    }
    None
}

async fn probe_espeak_bin() -> Option<&'static str> {
    for bin in ["espeak-ng", "espeak"] {
        if let Ok(out) = Command::new(bin).arg("--version").output().await {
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

async fn notify_hud(method: &str, arg: &str) {
    if std::env::var("ISOLINEAR_NO_QUICKSHELL_IPC")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return;
    }
    let _ = Command::new("quickshell")
        .args(["ipc", "--any-display", "call", "hud", method, arg])
        .output()
        .await;
}

async fn notify_hud_listening(listening: bool) {
    notify_hud("setListening", if listening { "true" } else { "false" }).await;
}

async fn notify_hud_speaking(speaking: bool) {
    notify_hud("setSpeaking", if speaking { "true" } else { "false" }).await;
}

async fn notify_hud_hands_free(active: bool) {
    notify_hud("setHandsFree", if active { "true" } else { "false" }).await;
}

/// Synthesizes spoken prose offline and plays it with mid-flight interruption.
///
/// Prefers `piper-tts` neural ONNX when installed with a model, falling back to
/// `espeak-ng`, and plays via `PipeWire` (`pw-play` / `aplay`) interruptible via
/// [`stop_active_tts`].
pub async fn speak_response(text: &str, config: &TtsConfig) -> Result<SpeakOutcome> {
    let _ = stop_active_tts().await;

    let spoken_text = sanitize_text_for_speech(text);
    if spoken_text.is_empty() {
        return Ok(SpeakOutcome {
            engine: "none".to_string(),
            spoken_text,
            wav_bytes: 0,
            duration_ms: 0,
            played: false,
            interrupted: false,
            output_wav: None,
        });
    }

    let wav_path = config
        .output_wav
        .clone()
        .unwrap_or_else(|| default_temp_audio_path("tts"));
    let keep_wav = config.output_wav.is_some();

    let engine = synthesize_to_wav(&spoken_text, &wav_path, config).await?;
    let wav_data = std::fs::read(&wav_path)?;
    let wav_bytes = wav_data.len();
    let duration_ms = wav_duration_ms(&wav_data);

    let (played, interrupted) = if config.play_audio {
        play_wav_interruptible(&wav_path).await
    } else {
        (false, false)
    };

    if !keep_wav {
        let _ = std::fs::remove_file(&wav_path);
    }

    Ok(SpeakOutcome {
        engine,
        spoken_text,
        wav_bytes,
        duration_ms,
        played,
        interrupted,
        output_wav: keep_wav.then(|| wav_path.to_string_lossy().to_string()),
    })
}

async fn synthesize_to_wav(
    spoken_text: &str,
    wav_path: &Path,
    config: &TtsConfig,
) -> Result<String> {
    // 1. Prefer offline Piper neural TTS when both binary and `.onnx` model exist
    if let (Some(piper_bin), Some(model)) =
        (probe_piper_bin().await, resolve_tts_model_path(config))
    {
        use tokio::io::AsyncWriteExt;
        let mut child = Command::new(piper_bin)
            .args([
                "--model",
                model.to_string_lossy().as_ref(),
                "--output_file",
                wav_path.to_string_lossy().as_ref(),
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(spoken_text.as_bytes()).await;
            let _ = stdin.write_all(b"\n").await;
        }
        let out = child.wait_with_output().await?;
        if out.status.success() && wav_path.exists() {
            return Ok("piper".to_string());
        }
        tracing::warn!(
            "piper-tts failed ({:?}); falling back to espeak-ng",
            out.status.code()
        );
    }

    // 2. Offline lightweight fallback via espeak-ng
    if let Some(espeak_bin) = probe_espeak_bin().await {
        let rate = config.rate_wpm.clamp(90, 320).to_string();
        let out = Command::new(espeak_bin)
            .args([
                "-s",
                &rate,
                "-w",
                wav_path.to_string_lossy().as_ref(),
                spoken_text,
            ])
            .output()
            .await?;
        if out.status.success() && wav_path.exists() {
            return Ok("espeak-ng".to_string());
        }
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(AgentError::Unavailable(format!(
            "espeak-ng speech synthesis failed: {stderr}"
        )));
    }

    Err(AgentError::Unavailable(
        "No offline TTS engine found (install `espeak-ng` or `piper-tts` with an ONNX voice model)"
            .to_string(),
    ))
}

async fn play_wav_interruptible(wav_path: &Path) -> (bool, bool) {
    let pid_file = tts_pid_file_path();
    let wav_arg = wav_path.to_string_lossy().to_string();

    for (bin, args) in [
        ("pw-play", vec![wav_arg.as_str()]),
        ("aplay", vec!["-q", wav_arg.as_str()]),
    ] {
        let spawned = Command::new(bin)
            .args(&args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();

        if let Ok(mut child) = spawned {
            if let Some(pid) = child.id() {
                let _ = std::fs::write(&pid_file, pid.to_string());
            }
            notify_hud_speaking(true).await;

            let wait_res = child.wait().await;
            let _ = std::fs::remove_file(&pid_file);
            notify_hud_speaking(false).await;

            return match wait_res {
                Ok(status) if status.success() => (true, false),
                Ok(_) | Err(_) => (true, true),
            };
        }
    }

    (false, false)
}

async fn transcribe_wav_file(wav_path: &Path, config: &VoiceConfig) -> Result<Option<String>> {
    let Some(bin) = probe_whisper_bin().await else {
        return Ok(None);
    };
    let Some(model) = resolve_model_path(config) else {
        return Ok(None);
    };
    let out = Command::new(bin)
        .args([
            "-m",
            model.to_string_lossy().as_ref(),
            "-f",
            wav_path.to_string_lossy().as_ref(),
            "-nt",
        ])
        .output()
        .await?;
    if !out.status.success() {
        let err_msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        tracing::warn!("whisper-cli transcription failed: {err_msg}");
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() || text.eq_ignore_ascii_case("[BLANK_AUDIO]") {
        return Ok(None);
    }
    Ok(Some(text))
}

async fn record_audio_chunk(wav_path: &Path, duration_ms: u64) -> Result<Vec<u8>> {
    let mut child = Command::new("pw-record")
        .args([
            "--format",
            "s16",
            "--rate",
            "16000",
            "--channels",
            "1",
            wav_path.to_string_lossy().as_ref(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| AgentError::Unavailable(format!("PipeWire pw-record unavailable: {e}")))?;

    tokio::time::sleep(tokio::time::Duration::from_millis(
        duration_ms.clamp(250, 5000),
    ))
    .await;

    if let Some(pid) = child.id() {
        let _ = Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .output()
            .await;
    }
    let graceful =
        tokio::time::timeout(tokio::time::Duration::from_millis(800), child.wait()).await;
    if graceful.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }

    let bytes = std::fs::read(wav_path).unwrap_or_default();
    let _ = std::fs::remove_file(wav_path);
    Ok(bytes)
}

/// Runs hands-free energy-based VAD listening over `PipeWire` with optional wake-word gating
/// (`"Computer, ..."`).
///
/// Calling this again while a listener is active cleanly toggles hands-free mode off.
/// Speech onset automatically interrupts any active TTS playback for instant barge-in.
pub async fn listen_hands_free(config: &VoiceConfig, vad: &VadConfig) -> Result<usize> {
    if stop_hands_free_listener().await {
        return Ok(0);
    }

    let pid_file = vad_pid_file_path();
    let _ = std::fs::write(&pid_file, std::process::id().to_string());
    let _pid_guard = FileCleanupGuard(&pid_file);

    notify_hud_hands_free(true).await;

    let chunk_path = default_temp_audio_path("vad_chunk");
    let utter_path = default_temp_audio_path("vad_utter");
    let _chunk_guard = FileCleanupGuard(&chunk_path);
    let _utter_guard = FileCleanupGuard(&utter_path);

    let mut speech_pcm: Vec<u8> = Vec::new();
    let mut speech_chunks: usize = 0;
    let mut silent_after_speech: usize = 0;
    let mut dispatched_count: usize = 0;

    loop {
        if !pid_file.exists() {
            break;
        }
        if let Some(max_u) = vad.max_utterances {
            if dispatched_count >= max_u {
                break;
            }
        }

        let wav_bytes = record_audio_chunk(&chunk_path, vad.chunk_ms).await?;
        let rms = compute_wav_rms_i16(&wav_bytes).unwrap_or(0.0);

        if rms >= vad.speech_threshold {
            if speech_chunks == 0 {
                // Barge-in: immediately interrupt active Computer speech when operator speaks
                let _ = stop_active_tts().await;
                notify_hud_listening(true).await;
            }
            if let Some((_, pcm)) = extract_wav_pcm16_payload(&wav_bytes) {
                speech_pcm.extend_from_slice(pcm);
            }
            speech_chunks += 1;
            silent_after_speech = 0;
        } else if speech_chunks > 0 {
            silent_after_speech += 1;
        }

        let ready_to_finalize = speech_chunks > 0
            && (silent_after_speech >= vad.trailing_silence_chunks
                || speech_chunks >= vad.max_utterance_chunks);

        if ready_to_finalize {
            notify_hud_listening(false).await;
            let combined_wav = write_pcm16_wav(&speech_pcm, 16_000);
            let _ = std::fs::write(&utter_path, combined_wav);

            if let Some(raw_text) = transcribe_wav_file(&utter_path, config).await? {
                let maybe_cmd = vad.wake_word.as_deref().map_or_else(
                    || Some(raw_text.clone()),
                    |ww| extract_wake_word_command(&raw_text, ww),
                );
                if let Some(cmd) = maybe_cmd {
                    notify_hud("submit", &cmd).await;
                    dispatched_count += 1;
                }
            }

            let _ = std::fs::remove_file(&utter_path);
            speech_pcm.clear();
            speech_chunks = 0;
            silent_after_speech = 0;
        }
    }

    notify_hud_listening(false).await;
    notify_hud_hands_free(false).await;
    Ok(dispatched_count)
}

/// Triggers toggle-mode voice capture and dispatches the transcribed speech command to the HUD.
///
/// If a voice recording is already active when called, stops the active recording immediately
/// so the primary session proceeds straight to transcription. Automatically interrupts any
/// active TTS response for instant barge-in.
pub async fn trigger_voice_command(config: &VoiceConfig) -> Result<()> {
    // Immediately silence active TTS response if operator activates push-to-talk
    let _ = stop_active_tts().await;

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
                            .output()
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

    notify_hud("submit", &message).await;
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

    #[test]
    fn test_sanitize_text_for_speech_strips_markdown_and_code_blocks() {
        let md = "### Ship Status Report: `ALL SYSTEMS NOMINAL`\n\n\
                  * **Alert Posture**: [Sensor Array](https://example.com) nominal\n\
                  ```json\n{\"raw\": true}\n```\n\
                  * **Failed Units**: `0`";
        let spoken = sanitize_text_for_speech(md);
        assert!(spoken.contains("Ship Status Report: ALL SYSTEMS NOMINAL"));
        assert!(spoken.contains("Sensor Array nominal"));
        assert!(spoken.contains("Failed Units: 0"));
        assert!(!spoken.contains("```"));
        assert!(!spoken.contains("https://example.com"));
        assert!(!spoken.contains("\"raw\""));
    }

    #[test]
    fn test_wav_pcm16_roundtrip_and_rms_vad_classification() {
        // 1. Pure silence -> RMS 0.0
        let silent_pcm = vec![0u8; 3200];
        let silent_wav = write_pcm16_wav(&silent_pcm, 16_000);
        assert_eq!(wav_duration_ms(&silent_wav), 100);
        let silent_rms = compute_wav_rms_i16(&silent_wav).unwrap_or(1.0);
        assert!(
            silent_rms < 0.001,
            "Expected near-zero RMS, got {silent_rms}"
        );

        // 2. Loud voice-band square wave -> RMS ~0.5
        let mut loud_pcm = Vec::with_capacity(3200);
        for idx in 0..1600 {
            let sample: i16 = if idx % 2 == 0 { 16_384 } else { -16_384 };
            loud_pcm.extend_from_slice(&sample.to_le_bytes());
        }
        let loud_wav = write_pcm16_wav(&loud_pcm, 16_000);
        let loud_rms = compute_wav_rms_i16(&loud_wav).unwrap_or(0.0);
        assert!(loud_rms > 0.45, "Expected loud RMS > 0.45, got {loud_rms}");

        // 3. Invalid/truncated bytes -> None
        assert_eq!(compute_wav_rms_i16(b"NOT_A_WAV"), None);
    }

    #[test]
    fn test_extract_wake_word_command_matches_and_gates_ambient_speech() {
        assert_eq!(
            extract_wake_word_command("Computer, turn down the brightness", "computer").as_deref(),
            Some("turn down the brightness")
        );
        assert_eq!(
            extract_wake_word_command("Hey computer: status report", "computer").as_deref(),
            Some("status report")
        );
        assert_eq!(
            extract_wake_word_command("Okay Computer pull up a control console", "computer")
                .as_deref(),
            Some("pull up a control console")
        );
        // Ambient speech without wake word must be gated out
        assert_eq!(
            extract_wake_word_command("just talking in the room", "computer"),
            None
        );
        // Partial word collision must not trigger
        assert_eq!(
            extract_wake_word_command("computers are cool", "computer"),
            None
        );
        // Bare wake word with no command must not dispatch empty prompt
        assert_eq!(extract_wake_word_command("Computer,", "computer"), None);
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

    #[tokio::test]
    async fn test_stop_active_tts_and_vad_clean_stale_pid_files(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let tts_pid = tmp.path().join("stale_tts.pid");
        let vad_pid = tmp.path().join("stale_vad.pid");
        std::fs::write(&tts_pid, "99999998")?;
        std::fs::write(&vad_pid, "99999997")?;
        std::env::set_var("ISOLINEAR_TTS_PID_FILE", &tts_pid);
        std::env::set_var("ISOLINEAR_VAD_PID_FILE", &vad_pid);

        assert!(!stop_active_tts().await);
        assert!(!tts_pid.exists());
        assert!(!stop_hands_free_listener().await);
        assert!(!vad_pid.exists());

        std::env::remove_var("ISOLINEAR_TTS_PID_FILE");
        std::env::remove_var("ISOLINEAR_VAD_PID_FILE");
        Ok(())
    }
}
