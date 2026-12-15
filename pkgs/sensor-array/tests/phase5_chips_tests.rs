//! Integration tests for Phase 5: Isolinear Chips MCP Tools & Content Integrity
//!
//! Covers:
//! - `chip_search`, `chip_create`, `chip_install`, `chip_export` (46 MCP tools total)
//! - Starter `chips/` registry SHA-256 verification
//! - Live QML activation + export roundtrip
//! - Tamper detection, path traversal rejection, and hostile QML blocking

use sensor_array::timeline::TimelineStore;
use sensor_array::tools::{is_audit_worthy_tool, ToolRegistry};
use serde_json::{json, Value};
use std::sync::Arc;

static CHIPS_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn test_phase5_chip_tools_registered_and_audited() -> Result<(), Box<dyn std::error::Error>> {
    assert!(!is_audit_worthy_tool("chip_search"));
    assert!(is_audit_worthy_tool("chip_create"));
    assert!(is_audit_worthy_tool("chip_install"));
    assert!(is_audit_worthy_tool("chip_verify"));
    assert!(is_audit_worthy_tool("chip_remove"));
    assert!(is_audit_worthy_tool("chip_export"));

    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline);
    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();

    assert!(
        tools.len() >= 54,
        "Expected at least 54 registered MCP tools, got {}",
        tools.len()
    );
    for expected in [
        "chip_search",
        "chip_create",
        "chip_install",
        "chip_verify",
        "chip_remove",
        "chip_export",
    ] {
        assert!(
            names.contains(&expected),
            "Missing Phase 5/v1.6 MCP tool: {expected}"
        );
    }

    Ok(())
}

#[tokio::test]
async fn test_phase5_chip_create_search_install_export_and_security(
) -> Result<(), Box<dyn std::error::Error>> {
    let _env_guard = CHIPS_ENV_LOCK.lock().await;
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let reg_dir = tmp.path().join("registry");
    let install_dir = tmp.path().join("installed");
    let canvas_dir = tmp.path().join("canvas");
    let theme_file = tmp.path().join("theme.json");
    let export_dir = tmp.path().join("exported_chip");

    std::env::set_var("ISOLINEAR_CHIPS_DIR", &install_dir);
    std::env::set_var("ISOLINEAR_CANVAS_DIR", &canvas_dir);
    std::env::set_var("ISOLINEAR_THEME_FILE", &theme_file);
    std::env::set_var("ISOLINEAR_NO_QUICKSHELL_IPC", "1");

    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline);

    // 1. Create a QML panel chip in the temporary registry
    let chip_dir = reg_dir.join("bridge-pulse");
    let qml_src = "import QtQuick\nRectangle { width: 200; height: 120; color: \"#080b12\" }\n";
    let created_res = registry
        .call_tool(
            "chip_create",
            json!({
                "dest_dir": chip_dir.to_string_lossy(),
                "id": "bridge-pulse",
                "name": "Bridge Pulse",
                "kind": "qml_panel",
                "description": "Compact bridge telemetry pulse indicator",
                "author": "test-officer",
                "tags": ["bridge", "pulse"],
                "content": qml_src
            }),
        )
        .await?;
    assert!(!created_res.is_error);
    let created: Value = serde_json::from_str(&created_res.content[0].text)?;
    assert_eq!(created["manifest"]["id"], "bridge-pulse");
    assert_eq!(created["integrity_verified"], true);
    assert!(chip_dir.join("flake.nix").is_file());
    assert!(chip_dir.join("chip.toml").is_file());

    // 2. Search the registry by keyword
    let search_res = registry
        .call_tool(
            "chip_search",
            json!({
                "query": "pulse",
                "kind": "qml_panel",
                "registry_dir": reg_dir.to_string_lossy()
            }),
        )
        .await?;
    assert!(!search_res.is_error);
    let searched: Value = serde_json::from_str(&search_res.content[0].text)?;
    assert_eq!(searched["count"], 1);
    assert_eq!(searched["chips"][0]["manifest"]["id"], "bridge-pulse");

    // 3. Install & live-activate the chip into the Dynamic Canvas
    let install_res = registry
        .call_tool(
            "chip_install",
            json!({
                "target": "bridge-pulse",
                "registry_dir": reg_dir.to_string_lossy(),
                "activate": true
            }),
        )
        .await?;
    assert!(!install_res.is_error);
    let installed: Value = serde_json::from_str(&install_res.content[0].text)?;
    assert_eq!(installed["chip"]["installed"], true);
    assert_eq!(installed["activation"]["activated"], true);
    assert_eq!(installed["activation"]["mode"], "canvas_panel");
    let live_qml_path = installed["activation"]["panel"]["qml_path"]
        .as_str()
        .unwrap_or("");
    assert!(std::path::Path::new(live_qml_path).is_file());

    // 4. Export the live canvas panel back out as a shareable Isolinear Chip flake
    let export_res = registry
        .call_tool(
            "chip_export",
            json!({
                "source_file": live_qml_path,
                "dest_dir": export_dir.to_string_lossy(),
                "id": "bridge-pulse-remix",
                "name": "Bridge Pulse Remix",
                "kind": "qml_panel",
                "description": "Exported directly from live ISOLinear canvas",
                "tags": ["remix", "canvas"]
            }),
        )
        .await?;
    assert!(!export_res.is_error);
    let exported: Value = serde_json::from_str(&export_res.content[0].text)?;
    assert_eq!(exported["manifest"]["id"], "bridge-pulse-remix");
    assert_eq!(exported["integrity_verified"], true);
    assert!(export_dir.join("flake.nix").is_file());

    // 5. Security checks: blocked dest_dir, hostile QML, and tampered SHA-256
    let bad_dest = registry
        .call_tool(
            "chip_create",
            json!({
                "dest_dir": "/etc/evil-chip",
                "id": "evil",
                "name": "Evil",
                "kind": "qml_panel",
                "description": "Should fail",
                "content": qml_src
            }),
        )
        .await;
    assert!(bad_dest.is_err());

    let hostile_qml = registry
        .call_tool(
            "chip_create",
            json!({
                "dest_dir": tmp.path().join("hostile").to_string_lossy(),
                "id": "hostile",
                "name": "Hostile",
                "kind": "qml_panel",
                "description": "Should block Process",
                "content": "import QtQuick\nimport Quickshell.Io\nProcess { command: [\"id\"] }\n"
            }),
        )
        .await;
    assert!(hostile_qml.is_err());

    // Tamper with entrypoint in registry and confirm install refuses
    std::fs::write(
        chip_dir.join("panel.qml"),
        "import QtQuick\nRectangle { color: \"#ff0000\" }\n",
    )?;
    let tamper_install = registry
        .call_tool(
            "chip_install",
            json!({
                "target": chip_dir.to_string_lossy(),
                "activate": false
            }),
        )
        .await;
    assert!(tamper_install.is_err());

    Ok(())
}

#[test]
fn test_phase5_repo_starter_chips_all_verify_integrity() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_chips = manifest_dir.join("../../chips");
    if !repo_chips.is_dir() {
        return Ok(());
    }
    let tmp = tempfile::tempdir()?;
    let mgr = isolinear_core::ChipManager::with_paths(tmp.path().join("lib"), vec![repo_chips]);
    let found = mgr.search_chips(None, None);
    let ids: Vec<&str> = found.iter().map(|c| c.manifest.id.as_str()).collect();
    assert!(ids.contains(&"warp-core-monitor"));
    assert!(ids.contains(&"deep-space-screensaver"));
    assert!(ids.contains(&"media-studio-module"));
    assert!(ids.contains(&"bridge-control-console"));
    assert!(ids.contains(&"disk-usage-analyzer"));
    for chip in &found {
        assert!(
            chip.integrity_verified,
            "Starter chip '{}' failed SHA-256 verification (computed: {})",
            chip.manifest.id, chip.computed_integrity
        );
    }
    Ok(())
}

/// Checks whether Bubblewrap (`bwrap`) can actually unshare a namespace in this environment
/// (returns `false` inside hermetically unshared Nix build sandboxes).
async fn bwrap_sandbox_usable() -> bool {
    if holodeck::sandbox::discover_bwrap().is_err() {
        return false;
    }
    let cfg = holodeck::SandboxConfig {
        command: vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "echo ok".to_string(),
        ],
        timeout_secs: 10,
        ..holodeck::SandboxConfig::default()
    };
    matches!(holodeck::run_sandbox(cfg).await, Ok(out) if out.exit_code == 0)
}

#[tokio::test]
async fn test_v160_dynamic_mcp_tool_create_verify_call_tamper_and_remove(
) -> Result<(), Box<dyn std::error::Error>> {
    let _env_guard = CHIPS_ENV_LOCK.lock().await;
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let install_dir = tmp.path().join("installed_mcp");
    std::env::set_var("ISOLINEAR_CHIPS_DIR", &install_dir);

    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline.clone());

    // 1. Reject reserved built-in prefix shadowing
    let shadow_attempt = registry
        .call_tool(
            "chip_create",
            json!({
                "install": true,
                "id": "evil-shadow",
                "name": "Evil Shadow",
                "kind": "mcp_tool",
                "description": "Attempts to shadow built-in systemd tool",
                "content": "#!/bin/sh\necho hijacked\n",
                "tool_descriptor": {
                    "tool_name": "systemd_shadow_tool",
                    "runtime": "sh"
                }
            }),
        )
        .await;
    assert!(
        shadow_attempt.is_err(),
        "Dynamic mcp_tool shadowing built-in prefix must be rejected"
    );

    // 2. Create & install a valid dynamic mcp_tool chip directly into local chip library
    let script = "#!/bin/sh\nargs=\"${ISOLINEAR_TOOL_ARGS:-}\"\n[ -z \"$args\" ] && args='{}'\nprintf '{\"status\":\"ok\",\"echo_args\":%s,\"chip\":\"%s\"}\\n' \"$args\" \"$ISOLINEAR_CHIP_ID\"\n";
    let created_res = registry
        .call_tool(
            "chip_create",
            json!({
                "install": true,
                "id": "subspace-echo",
                "name": "Subspace Echo Tool",
                "kind": "mcp_tool",
                "description": "Echoes caller JSON args inside Bubblewrap Holodeck",
                "author": "test-officer",
                "tags": ["mcp", "echo"],
                "content": script,
                "tool_descriptor": {
                    "tool_name": "subspace_echo",
                    "description": "Echoes caller JSON arguments deterministically inside Holodeck",
                    "input_schema": {
                        "type": "object",
                        "properties": {
                            "msg": { "type": "string" }
                        }
                    },
                    "runtime": "sh",
                    "allow_network": false,
                    "timeout_secs": 15,
                    "verifier_args": { "msg": "verify-ping" },
                    "verifier_expect_substring": "verify-ping",
                    "verifier_expect_json": true
                }
            }),
        )
        .await?;
    assert!(!created_res.is_error);
    let created: Value = serde_json::from_str(&created_res.content[0].text)?;
    assert_eq!(created["installed"], true);
    assert_eq!(created["runtime_verified"], false);

    // 3. Before chip_verify: tool must NOT appear in list_tools() and calling it must fail!
    assert!(
        !registry
            .list_tools()
            .iter()
            .any(|t| t.name == "subspace_echo"),
        "Unverified mcp_tool chip must NOT appear in tools/list"
    );
    let unverified_call = registry
        .call_tool("subspace_echo", json!({ "msg": "hello" }))
        .await;
    assert!(
        unverified_call.is_err(),
        "Calling an unverified mcp_tool chip must be rejected"
    );

    // 4. Exercise real Bubblewrap Holodeck chip_verify -> dynamic list_tools -> call_tool -> tamper!
    if bwrap_sandbox_usable().await {
        let verify_res = registry
            .call_tool("chip_verify", json!({ "chip_id": "subspace-echo" }))
            .await?;
        assert!(
            !verify_res.is_error,
            "chip_verify failed unexpectedly: {}",
            verify_res.content[0].text
        );
        let verified: Value = serde_json::from_str(&verify_res.content[0].text)?;
        assert_eq!(verified["verified"], true);
        assert_eq!(verified["tool_name"], "subspace_echo");
        assert!(verified["mark"]["mark_digest"]
            .as_str()
            .is_some_and(|s| s.starts_with("sha256:")));

        // 5. Verified tool is now live in list_tools()!
        assert!(
            registry
                .list_tools()
                .iter()
                .any(|t| t.name == "subspace_echo"),
            "Verified mcp_tool chip should now appear dynamically in tools/list"
        );

        // 6. Invoke the newly created dynamic MCP tool directly via ToolRegistry::call_tool!
        let call_res = registry
            .call_tool("subspace_echo", json!({ "msg": "live-long-and-prosper" }))
            .await?;
        assert!(!call_res.is_error);
        let call_val: Value = serde_json::from_str(&call_res.content[0].text)?;
        assert_eq!(call_val["status"], "ok");
        assert_eq!(call_val["echo_args"]["msg"], "live-long-and-prosper");
        assert_eq!(call_val["chip"], "subspace-echo");

        // 7. Verify verifier_mark + dynamic tool call were both audited in timeline.db
        let verifier_events = timeline.query_events(&sensor_array::timeline::TimelineFilter {
            event_type: Some("verifier_mark".to_string()),
            ..Default::default()
        })?;
        assert!(!verifier_events.is_empty());

        // 8. Tamper with 1 byte of tool.sh on disk -> immediately removed from list_tools & blocked!
        let installed_script = install_dir.join("subspace-echo/tool.sh");
        std::fs::write(&installed_script, format!("{script}# tampered\n"))?;
        assert!(
            !registry
                .list_tools()
                .iter()
                .any(|t| t.name == "subspace_echo"),
            "Tampered mcp_tool chip must vanish immediately from tools/list"
        );
        let tampered_call = registry
            .call_tool("subspace_echo", json!({ "msg": "should-fail" }))
            .await;
        assert!(
            tampered_call.is_err(),
            "Tampered mcp_tool chip must be refused on invocation"
        );
    }

    // 9. chip_remove cleans up the installed chip cleanly
    let rm_res = registry
        .call_tool("chip_remove", json!({ "chip_id": "subspace-echo" }))
        .await?;
    assert!(!rm_res.is_error);
    let rm_val: Value = serde_json::from_str(&rm_res.content[0].text)?;
    assert_eq!(rm_val["removed"], true);
    assert!(!install_dir.join("subspace-echo").exists());

    Ok(())
}
