//! `agent-bridge` library: Ambient HUD agent orchestrator & MCP client bridge.

#![deny(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    missing_docs,
    rust_2018_idioms
)]
#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc)]

pub mod error;
pub mod hmi;
pub mod llm;
pub mod mcp_client;
pub mod opener;
pub mod planner;
pub mod proposal;
pub mod session;
pub mod telemetry;
pub mod voice;

pub use error::{AgentError, Result};
pub use hmi::{execute_hmi_action, validate_hmi_tool_call, ALLOWED_HMI_TOOLS};
pub use llm::{ChatMessage, LlmClient, LlmConfig, LlmProvider, LlmToolCall, LlmTurnOutcome};
pub use mcp_client::{McpClient, McpSession};
pub use opener::{execute_intent_open, OpenExecutionOutcome, OpenOptions, SandboxPolicy};
pub use planner::{AgentEvent, AgentOrchestrator};
pub use proposal::{
    apply_unified_diff_to_repo, execute_approved_proposal, reverse_unified_diff_in_repo,
    undo_last_proposal, ApplyOutcome, ExecutionLedgerEntry, PendingProposal, ProposalStore,
    UndoOutcome,
};
pub use session::{resolve_followup_intent, FollowUpIntent, SessionState, SessionStore};
pub use telemetry::{query_hud_telemetry, HudTelemetry};
pub use voice::{
    compute_wav_rms_i16, extract_wake_word_command, listen_hands_free, sanitize_text_for_speech,
    speak_response, stop_active_tts, stop_active_voice_recording, stop_hands_free_listener,
    trigger_voice_command, SpeakOutcome, TtsConfig, VadConfig, VoiceConfig,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_agent_event_serialization() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let event = AgentEvent::Thought {
            content: "Analyzing telemetry".to_string(),
        };
        let serialized = serde_json::to_string(&event)?;
        assert!(serialized.contains("\"type\":\"thought\""));
        assert!(serialized.contains("Analyzing telemetry"));
        Ok(())
    }

    #[test]
    fn test_tool_call_event_serialization() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let event = AgentEvent::ToolCall {
            name: "network_get_status".to_string(),
            arguments: serde_json::json!({}),
        };
        let serialized = serde_json::to_string(&event)?;
        assert!(serialized.contains("\"type\":\"tool_call\""));
        assert!(serialized.contains("\"name\":\"network_get_status\""));
        Ok(())
    }
}
