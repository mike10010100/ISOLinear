//! `agent-bridge` library: Ambient HUD agent orchestrator & MCP client bridge.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]

pub mod error;
pub mod mcp_client;
pub mod planner;
pub mod telemetry;
pub mod voice;

pub use error::{AgentError, Result};
pub use mcp_client::McpClient;
pub use planner::{AgentEvent, AgentOrchestrator};
pub use telemetry::{query_hud_telemetry, HudTelemetry};
pub use voice::{trigger_voice_command, VoiceConfig};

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
