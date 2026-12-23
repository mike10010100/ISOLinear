//! Integration tests for v1.10.0 Proactive Self-Healing Standing Orders (`triage_prompt`)
//! and Live Community Chip Gallery (`chip_search` remote index + offline cache fallback).

use sensor_array::timeline::TimelineStore;
use sensor_array::tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::Arc;

static V1100_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn test_v1100_triage_prompt_standing_order_and_community_chip_gallery(
) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = V1100_ENV_LOCK.lock().await;
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let orders_file = tmp.path().join("orders.json");
    let cache_file = tmp.path().join("chip-index-cache.json");
    let install_dir = tmp.path().join("installed-chips");
    let registry_dir = tmp.path().join("local-registry");
    std::fs::create_dir_all(&install_dir)?;
    std::fs::create_dir_all(&registry_dir)?;

    std::env::set_var("ISOLINEAR_ORDERS_FILE", &orders_file);
    std::env::set_var("ISOLINEAR_NO_TRIAGE_SPAWN", "1");
    std::env::set_var("ISOLINEAR_CHIP_INDEX_CACHE", &cache_file);

    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(Arc::clone(&timeline));

    // 1. Create and execute a proactive `triage_prompt` Standing Order
    let create_res = registry
        .call_tool(
            "orders_create",
            json!({
                "id": "self-heal-diag",
                "name": "Proactive Memory Triage",
                "interval_secs": 30,
                "cooldown_secs": 300,
                "check": {
                    "kind": "mcp_tool",
                    "tool_name": "system_get_health",
                    "arguments": {}
                },
                "condition": {
                    "kind": "json_number_gt",
                    "path": "memory.used_percent",
                    "threshold": -1.0
                },
                "action": {
                    "kind": "triage_prompt",
                    "title": "Diagnose {order_name}",
                    "prompt": "Inspect read-only telemetry for {observation} and stage a reversible Proposal Card.",
                    "max_turns": 12
                }
            }),
        )
        .await?;
    assert!(!create_res.is_error);
    let created: Value = serde_json::from_str(&create_res.content[0].text)?;
    assert_eq!(created["action"]["kind"], "triage_prompt");
    // Clamped strictly to max 6 turns
    assert_eq!(created["action"]["max_turns"], 6);

    let run_res = registry
        .call_tool(
            "orders_run_now",
            json!({ "id": "self-heal-diag", "bypass_cooldown": true }),
        )
        .await?;
    assert!(!run_res.is_error);
    let outcome: Value = serde_json::from_str(&run_res.content[0].text)?;
    assert_eq!(outcome["triggered"], true);
    assert_eq!(outcome["action_fired"], true);
    assert!(outcome["action_result"]
        .as_str()
        .is_some_and(|s| s.contains("triage_prompt") && s.contains("max_turns=6")));

    // 2. Test Live Community Chip Gallery via file:// index URL + caching + offline fallback
    let remote_index_path = tmp.path().join("community-index.json");
    let index_json = json!({
        "schema_version": 1,
        "registry": "isolinear-community-test",
        "chips": [
            {
                "id": "subspace-scanner",
                "name": "Subspace Signal Scanner",
                "version": "1.3.0",
                "kind": "qml_panel",
                "description": "Live harmonic spectrum analyzer panel.",
                "author": "starfleet",
                "tags": ["spectrum", "scanner", "qml"],
                "source": "github:mike10010100/ISOLinear#subspace-scanner",
                "integrity": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            }
        ]
    });
    std::fs::write(
        &remote_index_path,
        serde_json::to_string_pretty(&index_json)?,
    )?;
    let file_url = format!("file://{}", remote_index_path.display());

    let sync_res = registry
        .call_tool(
            "chip_search",
            json!({
                "include_remote": true,
                "index_url": file_url,
                "registry_dir": registry_dir.to_string_lossy(),
                "query": "subspace"
            }),
        )
        .await?;
    assert!(!sync_res.is_error);
    let sync_val: Value = serde_json::from_str(&sync_res.content[0].text)?;
    assert_eq!(sync_val["remote_synced"], true);
    assert!(cache_file.is_file());
    let gallery = sync_val["gallery"]
        .as_array()
        .ok_or("Missing gallery array")?;
    assert!(gallery
        .iter()
        .any(|g| g["id"] == "subspace-scanner" && g["origin"] == "community_index"));

    // 3. Offline fallback: unreachable local port still serves cached community entries cleanly
    let offline_res = registry
        .call_tool(
            "chip_search",
            json!({
                "include_remote": true,
                "index_url": "http://127.0.0.1:1/unreachable-index.json",
                "registry_dir": registry_dir.to_string_lossy(),
                "query": "subspace"
            }),
        )
        .await?;
    assert!(!offline_res.is_error);
    let offline_val: Value = serde_json::from_str(&offline_res.content[0].text)?;
    assert_eq!(offline_val["remote_synced"], false);
    assert!(offline_val["remote_error"].is_string());
    let cached_gallery = offline_val["gallery"]
        .as_array()
        .ok_or("Missing cached gallery")?;
    assert!(cached_gallery.iter().any(|g| g["id"] == "subspace-scanner"));

    // Clean up test env overrides
    std::env::remove_var("ISOLINEAR_ORDERS_FILE");
    std::env::remove_var("ISOLINEAR_NO_TRIAGE_SPAWN");
    std::env::remove_var("ISOLINEAR_CHIP_INDEX_CACHE");
    Ok(())
}
