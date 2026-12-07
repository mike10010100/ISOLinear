//! Tests for Ambient HUD action cards, MicroVM simulation routing, and voice config:
//! 1. `AgentEvent::Card` serialization and deserialization fidelity.
//! 2. MicroVM simulation routing resilience when offline.
//! 3. Voice configuration environment variable overrides.

use agent_bridge::mcp_client::McpClient;
use agent_bridge::planner::{AgentEvent, AgentOrchestrator};
use std::path::PathBuf;

#[test]
fn test_agent_event_card_serialization_roundtrip_system_proposal() {
    let card = AgentEvent::Card {
        proposal_id: Some("prop-printing-service".to_string()),
        category: "system_proposal".to_string(),
        title: "System Modification: Enable Printing Support".to_string(),
        summary: "Proposed declarative Nix module verified cleanly in Holodeck MicroVM."
            .to_string(),
        diff: Some("+  services.printing.enable = true;".to_string()),
        status: "passed".to_string(),
        action: Some("apply_system_change".to_string()),
        action_label: Some("Apply to Bare Metal".to_string()),
        target: Some("/tmp/isolinear-flake".to_string()),
    };

    let serialized = serde_json::to_string(&card).expect("Failed to serialize Card event");
    assert!(serialized.contains(r#""type":"card""#));
    assert!(serialized.contains(r#""category":"system_proposal""#));
    assert!(serialized.contains(r#""action":"apply_system_change""#));

    let deserialized: AgentEvent =
        serde_json::from_str(&serialized).expect("Failed to deserialize Card event");
    match deserialized {
        AgentEvent::Card {
            category,
            title,
            status,
            action,
            action_label,
            target,
            diff,
            ..
        } => {
            assert_eq!(category, "system_proposal");
            assert_eq!(title, "System Modification: Enable Printing Support");
            assert_eq!(status, "passed");
            assert_eq!(action, Some("apply_system_change".to_string()));
            assert_eq!(action_label, Some("Apply to Bare Metal".to_string()));
            assert_eq!(target, Some("/tmp/isolinear-flake".to_string()));
            assert!(diff
                .expect("Diff must be present")
                .contains("services.printing"));
        }
        other => panic!("Expected AgentEvent::Card, got: {other:?}"),
    }
}

#[test]
fn test_agent_event_card_serialization_roundtrip_diff_inspector() {
    let diff_content = "--- a/config.nix\n+++ b/config.nix\n@@ -1,3 +1,3 @@\n {\n-  theme = \"default\";\n+  theme = \"starfield\";\n }";
    let card = AgentEvent::Card {
        proposal_id: Some("prop-worktree-patch".to_string()),
        category: "diff_inspector".to_string(),
        title: "Worktree Patch Review".to_string(),
        summary: "Verified unified diff captured from ephemeral worktree.".to_string(),
        diff: Some(diff_content.to_string()),
        status: "verified".to_string(),
        action: Some("apply_git_patch".to_string()),
        action_label: Some("Apply Patch to Host Worktree".to_string()),
        target: Some("/tmp/sample-repo".to_string()),
    };

    let serialized = serde_json::to_string(&card).expect("Failed to serialize Card event");
    assert!(serialized.contains(r#""type":"card""#));
    assert!(serialized.contains(r#""category":"diff_inspector""#));
    assert!(serialized.contains(r#""action":"apply_git_patch""#));

    let deserialized: AgentEvent =
        serde_json::from_str(&serialized).expect("Failed to deserialize Card event");
    match deserialized {
        AgentEvent::Card {
            category,
            status,
            action,
            diff,
            ..
        } => {
            assert_eq!(category, "diff_inspector");
            assert_eq!(status, "verified");
            assert_eq!(action, Some("apply_git_patch".to_string()));
            assert!(diff.expect("Diff must be present").contains("starfield"));
        }
        other => panic!("Expected AgentEvent::Card, got: {other:?}"),
    }
}

#[tokio::test]
async fn test_microvm_simulation_execution() {
    let dead_socket = PathBuf::from("/tmp/isolinear_test_dead_socket_vm.sock");
    let mcp = McpClient::with_path(&dead_socket);
    let orchestrator = AgentOrchestrator::with_llm(mcp, None);

    let prompts = [
        "simulate system update in MicroVM",
        "microvm test",
        "vm test",
    ];

    for prompt in prompts {
        let res = orchestrator.execute(prompt).await;
        assert!(
            res.is_ok(),
            "MicroVM simulation execution must succeed for prompt: '{prompt}'"
        );
    }
}

#[test]
fn test_voice_config_duration_env_override() {
    std::env::set_var("ISOLINEAR_VOICE_DURATION_SECS", "8");
    let cfg = agent_bridge::VoiceConfig::default();
    assert_eq!(cfg.max_record_seconds, 8);
    std::env::remove_var("ISOLINEAR_VOICE_DURATION_SECS");
}
