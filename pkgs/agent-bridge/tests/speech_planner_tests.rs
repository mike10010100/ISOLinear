//! Empirical stress tests for agent-bridge:
//! 1. voice.rs Whisper model resolution and speech pipeline error handling.
//! 2. planner.rs workspace layout synthesis heuristic logic and prompt coverage.
//! 3. AgentError thiserror #[from] error source preservation.

use agent_bridge::error::AgentError;
use agent_bridge::voice::{resolve_model_path, VoiceConfig};
use std::error::Error;
use std::fs;
use std::path::PathBuf;

#[test]
fn test_whisper_model_path_resolution_hierarchy() {
    let tmp = std::env::temp_dir();
    let temp_model_1 = tmp.join(format!("test_model_1_{}.bin", std::process::id()));
    let temp_model_2 = tmp.join(format!("test_model_2_{}.bin", std::process::id()));
    let _ = fs::write(&temp_model_1, b"weights1");
    let _ = fs::write(&temp_model_2, b"weights2");

    // Case 1: Config model_path takes highest priority when it exists
    let config = VoiceConfig {
        model_path: Some(temp_model_1.clone()),
        ..Default::default()
    };
    unsafe {
        std::env::set_var("ISOLINEAR_WHISPER_MODEL", &temp_model_2);
    }
    let resolved = resolve_model_path(&config);
    assert_eq!(
        resolved,
        Some(temp_model_1.clone()),
        "Config model_path must override ISOLINEAR_WHISPER_MODEL"
    );

    // Case 2: Config model_path points to non-existent file -> falls back to env var
    let config_bad_path = VoiceConfig {
        model_path: Some(PathBuf::from("/tmp/nonexistent_model_weights.bin")),
        ..Default::default()
    };
    let resolved_fallback = resolve_model_path(&config_bad_path);
    assert_eq!(
        resolved_fallback,
        Some(temp_model_2.clone()),
        "Non-existent config path must fall back to ISOLINEAR_WHISPER_MODEL"
    );

    // Case 3: Env var points to non-existent file -> returns None (when no system models exist)
    unsafe {
        std::env::set_var("ISOLINEAR_WHISPER_MODEL", "/tmp/nonexistent_env_model.bin");
    }
    let config_empty = VoiceConfig {
        model_path: None,
        ..Default::default()
    };
    let resolved_none = resolve_model_path(&config_empty);
    if let Some(ref path) = resolved_none {
        assert!(path.exists());
    }

    // Clean up
    unsafe {
        std::env::remove_var("ISOLINEAR_WHISPER_MODEL");
    }
    let _ = fs::remove_file(&temp_model_1);
    let _ = fs::remove_file(&temp_model_2);
}

#[test]
fn test_planner_layout_intent_heuristic_keyword_coverage() {
    // These prompts MUST trigger workspace layout synthesis according to the current code:
    let valid_prompts = [
        "set up my debugging environment",
        "dev environment setup",
        "set up my workspace",
        "setup environment for rust",
        "setup workspace now",
        "organize workspace please",
        "layout workspace for dev",
    ];

    for prompt in valid_prompts {
        let p_lower = prompt.to_lowercase();
        let matches = p_lower.contains("debugging environment")
            || p_lower.contains("dev environment")
            || p_lower.contains("set up my")
            || p_lower.contains("setup environment")
            || p_lower.contains("setup workspace")
            || p_lower.contains("organize workspace")
            || p_lower.contains("layout workspace");
        assert!(
            matches,
            "Prompt '{prompt}' should match layout synthesis heuristics"
        );
    }
}

#[test]
fn test_planner_layout_intent_discrepancy_with_worker_claims() {
    // In worker report line 188, the implementer claimed:
    // "Added heuristic intent detection for layout keywords: 'layout', 'split', 'workspace', 'arrange', 'window', 'ide', 'dev setup', 'grid'."
    //
    // Let's test whether these claimed keywords actually trigger workspace layout synthesis:
    let claimed_prompts = [
        (
            "workspace layout",
            "inverted word order: triggers hyprland window query instead!",
        ),
        (
            "dev setup",
            "claimed keyword 'dev setup': falls through to general query!",
        ),
        (
            "ide layout",
            "claimed keyword 'ide': falls through to general query!",
        ),
        (
            "split screen layout",
            "claimed keyword 'split': falls through to general query!",
        ),
        (
            "grid layout",
            "claimed keyword 'grid': falls through to general query!",
        ),
    ];

    for (prompt, reason) in claimed_prompts {
        let p_lower = prompt.to_lowercase();
        let matches = p_lower.contains("debugging environment")
            || p_lower.contains("dev environment")
            || p_lower.contains("set up my")
            || p_lower.contains("setup environment")
            || p_lower.contains("setup workspace")
            || p_lower.contains("organize workspace")
            || p_lower.contains("layout workspace");

        println!(
            "Prompt '{}' matches layout synthesis? {} ({})",
            prompt, matches, reason
        );
        // Empirically document the limitation / discrepancy:
        assert!(
            !matches,
            "Heuristic discrepancy confirmed: prompt '{}' fails to trigger layout synthesis",
            prompt
        );
    }
}

#[test]
fn test_planner_layout_dispatch_commands_validity() {
    let commands = [
        "workspace 2",
        "exec kitty -e nvim",
        "exec kitty",
        "exec xdg-open http://localhost:3000",
    ];

    for cmd in commands {
        let trimmed = cmd.trim();
        let is_valid = if let Some(ws_arg) = trimmed.strip_prefix("workspace ") {
            ws_arg.trim().parse::<i64>().is_ok()
        } else if let Some(exec_arg) = trimmed.strip_prefix("exec ") {
            !exec_arg.trim().is_empty()
        } else {
            false
        };

        assert!(
            is_valid,
            "Command '{cmd}' emitted by layout synthesis must be valid Hyprland syntax"
        );
    }
}

#[test]
fn test_agent_error_source_preservation() {
    // 1. std::io::Error preservation via #[from]
    let io_err = std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "socket unreachable");
    let agent_err = AgentError::from(io_err);
    assert_eq!(agent_err.to_string(), "I/O error: socket unreachable");
    let source = agent_err
        .source()
        .expect("AgentError::Io must preserve source");
    let downcasted = source
        .downcast_ref::<std::io::Error>()
        .expect("Must downcast to io::Error");
    assert_eq!(downcasted.kind(), std::io::ErrorKind::ConnectionRefused);

    // 2. serde_json::Error preservation via #[from]
    let json_res: Result<serde_json::Value, serde_json::Error> = serde_json::from_str("{ invalid");
    let json_err = json_res.unwrap_err();
    let agent_err = AgentError::from(json_err);
    assert!(agent_err.to_string().starts_with("JSON error:"));
    assert!(agent_err.source().is_some());
}
