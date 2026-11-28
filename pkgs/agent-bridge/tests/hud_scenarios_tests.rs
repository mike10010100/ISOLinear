//! Tests for Ambient HUD Scenarios A & B:
//! 1. Scenario A: System Modification via Simulation (Ollama ROCm).
//! 2. Scenario B: Disposable Dev Workspace & Ephemeral Worktree Patch Capture.
//! 3. AgentEvent::Card serialization and deserialization fidelity.
//! 4. Planner prompt coverage and execution resilience.

use agent_bridge::mcp_client::McpClient;
use agent_bridge::planner::{AgentEvent, AgentOrchestrator};
use std::path::PathBuf;

#[test]
fn test_agent_event_card_serialization_roundtrip_system_proposal() {
    let card = AgentEvent::Card {
        proposal_id: Some("prop-ollama-rocm".to_string()),
        category: "system_proposal".to_string(),
        title: "System Modification: Enable Ollama (ROCm)".to_string(),
        summary: "Proposed declarative Nix module booted cleanly in Holodeck MicroVM in 3.4s."
            .to_string(),
        diff: Some(
            "+  services.ollama = {\n+    enable = true;\n+    acceleration = \"rocm\";\n+  };"
                .to_string(),
        ),
        status: "passed".to_string(),
        action: Some("apply_system_change".to_string()),
        action_label: Some("Apply to Bare Metal (Gen 42)".to_string()),
        target: Some("Bare Metal (/etc/nixos)".to_string()),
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
            assert_eq!(title, "System Modification: Enable Ollama (ROCm)");
            assert_eq!(status, "passed");
            assert_eq!(action, Some("apply_system_change".to_string()));
            assert_eq!(
                action_label,
                Some("Apply to Bare Metal (Gen 42)".to_string())
            );
            assert_eq!(target, Some("Bare Metal (/etc/nixos)".to_string()));
            assert!(diff
                .expect("Diff must be present")
                .contains("services.ollama"));
        }
        other => panic!("Expected AgentEvent::Card, got: {other:?}"),
    }
}

#[test]
fn test_agent_event_card_serialization_roundtrip_diff_inspector() {
    let diff_content = "--- a/src/main.cpp\n+++ b/src/main.cpp\n@@ -42,7 +42,7 @@\n-    char* buffer = (char*)malloc(1024);\n+    std::vector<uint8_t> buffer(1024);";
    let card = AgentEvent::Card {
        proposal_id: Some("prop-worktree-patch".to_string()),
        category: "diff_inspector".to_string(),
        title: "Disposable Dev Workspace: Patch Review".to_string(),
        summary: "Hermetic Bubblewrap container in throwaway Git worktree isolated memory leak."
            .to_string(),
        diff: Some(diff_content.to_string()),
        status: "verified".to_string(),
        action: Some("apply_git_patch".to_string()),
        action_label: Some("Apply Patch to Host Worktree".to_string()),
        target: Some("Host Repository (main worktree)".to_string()),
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
            assert!(diff
                .expect("Diff must be present")
                .contains("std::vector<uint8_t>"));
        }
        other => panic!("Expected AgentEvent::Card, got: {other:?}"),
    }
}

#[tokio::test]
async fn test_scenario_a_system_modification_execution() {
    let dead_socket = PathBuf::from("/tmp/isolinear_test_dead_socket_scen_a.sock");
    let mcp = McpClient::with_path(&dead_socket);
    let orchestrator = AgentOrchestrator::with_llm(mcp, None);

    let prompts = [
        "Computer, enable local Ollama LLM service with ROCm acceleration",
        "enable ollama service with rocm acceleration",
        "enable local ollama",
        "configure ollama rocm",
        "system modification: enable ollama",
    ];

    for prompt in prompts {
        let res = orchestrator.execute(prompt).await;
        assert!(
            res.is_ok(),
            "Scenario A execution must succeed for prompt: '{prompt}'"
        );
    }
}

#[tokio::test]
async fn test_scenario_b_disposable_workspace_execution() {
    let dead_socket = PathBuf::from("/tmp/isolinear_test_dead_socket_scen_b.sock");
    let mcp = McpClient::with_path(&dead_socket);
    let orchestrator = AgentOrchestrator::with_llm(mcp, None);

    let prompts = [
        "Computer, pull down this PR on GitHub, compile the C++ binary, and see why the tests fail",
        "pull down PR and fix tests",
        "compile and test pull request",
        "disposable dev workspace: evaluate PR",
        "review patch for memory leak in PR",
    ];

    for prompt in prompts {
        let res = orchestrator.execute(prompt).await;
        assert!(
            res.is_ok(),
            "Scenario B execution must succeed for prompt: '{prompt}'"
        );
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
