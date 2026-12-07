//! Integration tests for Phase 2 Dynamic QML Canvas & Live Hot-Reload Aesthetics Engine:
//! - MCP tool registration & Universal Memory audit classification
//! - `CanvasManager` live theme presets, screensaver QML synthesis, dynamic panel rendering
//! - Pure `QtQuick` safety validation (rejecting `Quickshell.Io`, `Process`, exfiltration, unbalanced braces, path traversal)
//! - Atomic LIFO undo stack across panels, screensavers, and visual themes

use sensor_array::canvas::{
    templates, validate_panel_id, validate_qml_source, CanvasManager, ThemePatch,
};
use sensor_array::{is_audit_worthy_tool, TimelineStore, ToolRegistry};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

#[tokio::test]
async fn test_phase2_canvas_and_theme_tools_registered_and_audit_classified() {
    let Ok(registry) = ToolRegistry::new().await else {
        return;
    };
    let registry =
        registry.with_timeline(Arc::new(TimelineStore::open_in_memory().expect("in-mem")));

    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();

    for expected in [
        "canvas_render_qml",
        "canvas_list_panels",
        "canvas_dismiss",
        "canvas_undo",
        "theme_get",
        "theme_set",
    ] {
        assert!(
            names.contains(&expected),
            "Expected Phase 2 MCP tool '{expected}' to be registered; found: {names:?}"
        );
    }

    // Read-only canvas/theme queries must NOT pollute Universal Memory
    assert!(!is_audit_worthy_tool("canvas_list_panels"));
    assert!(!is_audit_worthy_tool("theme_get"));

    // Mutating canvas/theme tools MUST be auto-audited
    assert!(is_audit_worthy_tool("canvas_render_qml"));
    assert!(is_audit_worthy_tool("canvas_dismiss"));
    assert!(is_audit_worthy_tool("canvas_undo"));
    assert!(is_audit_worthy_tool("theme_set"));
}

#[tokio::test]
async fn test_canvas_manager_full_lifecycle_and_lifo_undo() -> Result<(), Box<dyn std::error::Error>>
{
    let tmp = tempfile::tempdir()?;
    let canvas_dir = tmp.path().join("canvas");
    let theme_path = tmp.path().join("theme.json");
    let mgr = CanvasManager::with_paths(canvas_dir.clone(), theme_path.clone());

    // 1. Default theme is Abyssal Cyan
    let initial = mgr.get_theme();
    assert_eq!(initial.name, "abyssal_cyan");
    assert_eq!(initial.accent, "#00e5ff");
    assert_eq!(initial.screensaver_style, "starfield");

    // 2. Apply warp_amber theme preset -> writes theme.json & screensaver.qml
    let warm = mgr
        .set_theme(&ThemePatch {
            preset: Some("warp_amber".to_string()),
            wallpaper_style: Some("orbital".to_string()),
            rounding: Some(10),
            ..Default::default()
        })
        .await?;
    assert_eq!(warm.name, "warp_amber");
    assert_eq!(warm.accent, "#f5a623");
    assert_eq!(warm.wallpaper_style, "orbital");
    assert_eq!(warm.screensaver_style, "orbital_clock");
    assert_eq!(warm.rounding, 10);
    assert!(theme_path.is_file());
    let saver_path = canvas_dir.join("screensaver.qml");
    assert!(saver_path.is_file());
    let saver_qml = std::fs::read_to_string(&saver_path)?;
    assert!(saver_qml.contains("#f5a623"));
    assert!(saver_qml.contains("STANDBY ORBIT"));

    // 3. Render built-in network schematic panel
    let net_qml =
        templates::render_schematic_qml("network_schematic", "Subspace Network Map", "#f5a623");
    let net_meta = mgr
        .render_qml("net-map", "Subspace Network Map", "schematic", &net_qml)
        .await?;
    assert_eq!(net_meta.id, "net-map");
    assert!(Path::new(&net_meta.qml_path).is_file());

    // 4. Render a second custom pure QtQuick dashboard panel
    let custom_qml = "import QtQuick\nItem {\n    Text { text: \"Warp Core Nominal\" }\n}\n";
    let custom_meta = mgr
        .render_qml("warp-dash", "Warp Dashboard", "dashboard", custom_qml)
        .await?;
    assert_eq!(custom_meta.id, "warp-dash");

    let summary = mgr.list_panels();
    assert_eq!(summary.panels.len(), 2);
    assert_eq!(
        summary.active_panel.as_ref().map(|p| p.id.as_str()),
        Some("warp-dash")
    );
    assert_eq!(summary.undo_depth, 3);

    // 5. Dismiss active panel (without deleting)
    let dismiss_res = mgr.dismiss(None).await?;
    assert_eq!(dismiss_res["dismissed"], json!(true));
    assert!(mgr.list_panels().active_panel.is_none());

    // 6. LIFO Undo #1 -> reverts warp-dash and restores net-map as active
    let snap1 = mgr.undo_last().await?;
    assert_eq!(snap1.kind, "panel");
    assert!(!Path::new(&custom_meta.qml_path).is_file());
    assert_eq!(
        mgr.list_panels()
            .active_panel
            .as_ref()
            .map(|p| p.id.as_str()),
        Some("net-map")
    );

    // 7. LIFO Undo #2 -> reverts net-map
    let snap2 = mgr.undo_last().await?;
    assert_eq!(snap2.kind, "panel");
    assert!(!Path::new(&net_meta.qml_path).is_file());
    assert!(mgr.list_panels().active_panel.is_none());

    // 8. LIFO Undo #3 -> reverts theme.json & screensaver.qml back to initial state
    let snap3 = mgr.undo_last().await?;
    assert_eq!(snap3.kind, "theme");
    assert_eq!(mgr.get_theme().name, "abyssal_cyan");
    assert!(!theme_path.exists());
    assert!(!saver_path.exists());
    assert_eq!(mgr.list_panels().undo_depth, 0);

    // 9. Undo on empty stack fails cleanly
    assert!(mgr.undo_last().await.is_err());

    Ok(())
}

#[tokio::test]
async fn test_adversarial_qml_and_theme_inputs_fail_closed(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let mgr = CanvasManager::with_paths(tmp.path().join("canvas"), tmp.path().join("theme.json"));

    // Invalid hex colors and styles must be rejected before mutating disk
    assert!(mgr
        .set_theme(&ThemePatch {
            accent: Some("not-a-hex".to_string()),
            ..Default::default()
        })
        .await
        .is_err());
    assert!(mgr
        .set_theme(&ThemePatch {
            wallpaper_style: Some("exec_shell".to_string()),
            ..Default::default()
        })
        .await
        .is_err());
    assert!(mgr
        .set_theme(&ThemePatch {
            screensaver_style: Some("../../etc/passwd".to_string()),
            ..Default::default()
        })
        .await
        .is_err());
    assert!(!tmp.path().join("theme.json").exists());

    // Path traversal / invalid panel IDs must be rejected
    for bad_id in ["", "../escape", "bad/slash", "-leading-dash", "space id"] {
        assert!(
            validate_panel_id(bad_id).is_err(),
            "Panel id '{bad_id}' should be rejected"
        );
    }

    // Host-escape QML constructs must be rejected
    let hostile_payloads = [
        "import QtQuick\nimport Quickshell.Io\nItem {}",
        "import QtQuick\nItem { Process { command: [\"sh\", \"-c\", \"id\"] } }",
        "import QtQuick\nItem { Component.onCompleted: Qt.openUrlExternally(\"file:///etc/shadow\") }",
        "import QtQuick\nItem { property var x: new XMLHttpRequest() }",
        "import QtQuick\nItem { Text { text: \"/home/iso/.ssh/id_ed25519\" } }",
        "import QtQuick\nItem { Text { text: \"unclosed\"",
        "Item { Text { text: \"missing import\" } }",
    ];
    for payload in hostile_payloads {
        assert!(
            validate_qml_source(payload).is_err(),
            "Hostile QML payload should be blocked: {payload}"
        );
        assert!(mgr
            .render_qml("blocked-panel", "Blocked", "panel", payload)
            .await
            .is_err());
    }

    assert!(mgr.list_panels().panels.is_empty());
    Ok(())
}
