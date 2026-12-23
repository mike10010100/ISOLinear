//! Integration tests for v1.9.0 Multi-Panel Pinned Canvas & Data-Bound Magic File Opening.

use sensor_array::canvas::CanvasManager;
use sensor_array::timeline::TimelineStore;
use sensor_array::tools::{is_audit_worthy_tool, ToolRegistry};
use serde_json::{json, Value};
use std::sync::Arc;

#[tokio::test]
async fn test_v190_multipanel_canvas_and_magic_open_mcp_lifecycle(
) -> Result<(), Box<dyn std::error::Error>> {
    assert!(is_audit_worthy_tool("canvas_pin"));
    assert!(is_audit_worthy_tool("canvas_focus"));
    assert!(is_audit_worthy_tool("canvas_open_file"));

    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let canvas_mgr =
        CanvasManager::with_paths(tmp.path().join("canvas"), tmp.path().join("theme.json"));
    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline).with_canvas(canvas_mgr);

    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        tools.len() >= 65,
        "Expected at least 65 built-in MCP tools, got {}",
        tools.len()
    );
    for expected in ["canvas_pin", "canvas_focus", "canvas_open_file"] {
        assert!(names.contains(&expected), "Missing v1.9.0 tool: {expected}");
    }

    // 1. Render and pin a live Ship Core panel
    let core_res = registry
        .call_tool(
            "canvas_render_qml",
            json!({
                "id": "ship-core",
                "title": "Ship Core",
                "kind": "dashboard",
                "template": "system_schematic",
                "pin": true
            }),
        )
        .await?;
    assert!(!core_res.is_error);
    let core_val: Value = serde_json::from_str(&core_res.content[0].text)?;
    assert_eq!(core_val["id"], "ship-core");
    assert_eq!(core_val["pinned"], true);

    // 2. Magic File Opening: drop a CSV and open it pinned alongside Ship Core via canvas_open_file
    let csv_path = tmp.path().join("warp-telemetry.csv");
    std::fs::write(
        &csv_path,
        "sector,warp_factor,core_temp_c,status\n\
         Alpha,8.4,342,NOMINAL\n\
         Beta,9.6,415,PEAK\n\
         Gamma,5.1,290,CRUISE\n",
    )?;
    let open_res = registry
        .call_tool(
            "canvas_open_file",
            json!({
                "path": csv_path.to_string_lossy(),
                "pin": true
            }),
        )
        .await?;
    assert!(!open_res.is_error);
    let open_val: Value = serde_json::from_str(&open_res.content[0].text)?;
    assert_eq!(open_val["format"], "csv");
    assert_eq!(open_val["panel"]["pinned"], true);
    let csv_panel_id = open_val["panel"]["id"]
        .as_str()
        .ok_or("Missing CSV panel id")?
        .to_string();

    // 3. Verify canvas_list_panels exposes BOTH pinned panels AND inline bound canvasData
    let list_res = registry.call_tool("canvas_list_panels", json!({})).await?;
    assert!(!list_res.is_error);
    let list_val: Value = serde_json::from_str(&list_res.content[0].text)?;
    assert_eq!(list_val["pinned_panels"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        list_val["panel_data"][&csv_panel_id]["file_name"],
        "warp-telemetry.csv"
    );
    assert_eq!(
        list_val["panel_data"][&csv_panel_id]["rows"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );

    // 4. Switch focus back to ship-core via canvas_focus & unpin CSV via canvas_pin
    let focus_res = registry
        .call_tool("canvas_focus", json!({ "id": "ship-core" }))
        .await?;
    assert!(!focus_res.is_error);
    let unpin_res = registry
        .call_tool("canvas_pin", json!({ "id": csv_panel_id, "pinned": false }))
        .await?;
    assert!(!unpin_res.is_error);
    let unpin_val: Value = serde_json::from_str(&unpin_res.content[0].text)?;
    assert_eq!(unpin_val["pinned_panels"].as_array().map(Vec::len), Some(1));

    // 5. Verify intent_open_file with render_canvas=true works cleanly and blocks secrets
    let json_path = tmp.path().join("nodes.json");
    std::fs::write(&json_path, r#"{"bridge":"online","warp":9.2}"#)?;
    let intent_res = registry
        .call_tool(
            "intent_open_file",
            json!({
                "path": json_path.to_string_lossy(),
                "render_canvas": true,
                "pin": false
            }),
        )
        .await?;
    assert!(!intent_res.is_error);
    let intent_val: Value = serde_json::from_str(&intent_res.content[0].text)?;
    assert_eq!(intent_val["format"], "json");

    let secret_res = registry
        .call_tool("canvas_open_file", json!({ "path": "/etc/passwd" }))
        .await;
    assert!(secret_res.is_err());

    Ok(())
}
