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

#[tokio::test]
async fn test_phase5_chip_tools_registered_and_audited() -> Result<(), Box<dyn std::error::Error>> {
    assert!(!is_audit_worthy_tool("chip_search"));
    assert!(is_audit_worthy_tool("chip_create"));
    assert!(is_audit_worthy_tool("chip_install"));
    assert!(is_audit_worthy_tool("chip_export"));

    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline);
    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();

    assert!(
        tools.len() >= 46,
        "Expected at least 46 registered MCP tools, got {}",
        tools.len()
    );
    for expected in ["chip_search", "chip_create", "chip_install", "chip_export"] {
        assert!(
            names.contains(&expected),
            "Missing Phase 5 MCP tool: {expected}"
        );
    }

    Ok(())
}

#[tokio::test]
async fn test_phase5_chip_create_search_install_export_and_security(
) -> Result<(), Box<dyn std::error::Error>> {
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
    for chip in &found {
        assert!(
            chip.integrity_verified,
            "Starter chip '{}' failed SHA-256 verification (computed: {})",
            chip.manifest.id, chip.computed_integrity
        );
    }
    Ok(())
}
