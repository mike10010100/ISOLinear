//! Adversarial empirical tests for agent-bridge runtime behavior:
//! 1. Planner tool result execution when MCP socket is unavailable.
//! 2. Voice pipeline error handling when audio backend or model weights are missing.
//! 3. VoiceConfig adversarial environment variables and model path resolution.

use agent_bridge::error::AgentError;
use agent_bridge::mcp_client::McpClient;
use agent_bridge::planner::AgentOrchestrator;
use agent_bridge::voice::{resolve_model_path, trigger_voice_command, VoiceConfig};
use std::fs;
use std::path::PathBuf;

#[tokio::test]
async fn test_planner_tool_result_execution_offline_mcp() {
    // When MCP socket is absent, planner must handle dispatch errors gracefully
    // without crashing and emit error ToolResult events.
    let dead_socket = PathBuf::from("/tmp/isolinear_test_dead_socket_99999.sock");
    let mcp = McpClient::with_path(&dead_socket);
    assert!(!mcp.is_available(), "Dead socket must not be available");

    let orchestrator = AgentOrchestrator::with_llm(mcp, None);

    // Prompt that dispatches a Hyprland workspace switch via MCP
    let res = orchestrator.execute("switch to workspace 2").await;
    assert!(
        res.is_ok(),
        "Orchestrator should gracefully handle MCP connection failure in workspace dispatch"
    );
}

#[tokio::test]
async fn test_voice_trigger_when_pipewire_unavailable() {
    let config = VoiceConfig {
        wake_word: "computer".to_string(),
        max_record_seconds: 1,
        temp_audio_path: PathBuf::from("/tmp/isolinear_voice_test_unavail.wav"),
        model_path: None,
    };

    let res = trigger_voice_command(&config).await;
    // In headless test environment, pw-record is typically missing
    if let Err(err) = res {
        match err {
            AgentError::Unavailable(msg) => {
                assert!(
                    msg.contains("pw-record") || msg.contains("PipeWire"),
                    "Expected PipeWire unavailable error, got: {msg}"
                );
            }
            AgentError::Io(io_err) => {
                // Also acceptable if IO error directly propagated
                assert_eq!(io_err.kind(), std::io::ErrorKind::NotFound);
            }
            other => panic!("Unexpected error type from voice trigger: {other:?}"),
        }
    }
}

#[test]
fn test_voice_adversarial_model_path_resolution() {
    let tmp = std::env::temp_dir();
    let valid_model = tmp.join(format!("test_valid_weights_{}.bin", std::process::id()));
    fs::write(&valid_model, b"model bytes").expect("write model file");

    // Case 1: Empty environment variable must be rejected (file "" doesn't exist)
    unsafe {
        std::env::set_var("ISOLINEAR_WHISPER_MODEL", "");
    }
    let config = VoiceConfig::default();
    let resolved = resolve_model_path(&config);
    if let Some(ref p) = resolved {
        assert!(p.exists(), "Resolved path must exist on disk");
        assert_ne!(p, &PathBuf::from(""));
    }

    // Case 2: Whitespace-only environment variable must not match nonexistent file
    unsafe {
        std::env::set_var("ISOLINEAR_WHISPER_MODEL", "   /nonexistent/path/here   ");
    }
    let resolved = resolve_model_path(&config);
    if let Some(ref p) = resolved {
        assert!(p.exists());
    }

    // Case 3: Valid model file pointed to by ISOLINEAR_WHISPER_MODEL
    unsafe {
        std::env::set_var("ISOLINEAR_WHISPER_MODEL", &valid_model);
    }
    let resolved = resolve_model_path(&config);
    assert_eq!(resolved, Some(valid_model.clone()));

    // Clean up
    unsafe {
        std::env::remove_var("ISOLINEAR_WHISPER_MODEL");
    }
    let _ = fs::remove_file(&valid_model);
}

#[tokio::test]
async fn test_cli_binary_exit_codes_when_daemon_down() {
    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let dead_socket = "/tmp/isolinear_test_dead_socket_99999.sock";

    // 1. isolinear-agent tools must exit with status 1 when daemon is down
    let out = tokio::process::Command::new(bin_path)
        .arg("tools")
        .env("SENSOR_ARRAY_SOCKET", dead_socket)
        .output()
        .await
        .expect("execute isolinear-agent tools");
    assert_eq!(
        out.status.code(),
        Some(1),
        "isolinear-agent tools must exit with code 1 when daemon is down"
    );

    // 2. isolinear-agent ping must exit with status 1 when daemon is down
    let out = tokio::process::Command::new(bin_path)
        .arg("ping")
        .env("SENSOR_ARRAY_SOCKET", dead_socket)
        .output()
        .await
        .expect("execute isolinear-agent ping");
    assert_eq!(
        out.status.code(),
        Some(1),
        "isolinear-agent ping must exit with code 1 when daemon is down"
    );

    // 3. isolinear-agent timeline must exit with status 1 when daemon is down
    let out = tokio::process::Command::new(bin_path)
        .arg("timeline")
        .env("SENSOR_ARRAY_SOCKET", dead_socket)
        .output()
        .await
        .expect("execute isolinear-agent timeline");
    assert_eq!(
        out.status.code(),
        Some(1),
        "isolinear-agent timeline must exit with code 1 when daemon is down"
    );
}
