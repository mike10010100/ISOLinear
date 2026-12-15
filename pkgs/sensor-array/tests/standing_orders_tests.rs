//! Integration tests for v1.7.0 Standing Orders & Verifier-Gated Background Watchers.

use sensor_array::timeline::{TimelineFilter, TimelineStore};
use sensor_array::tools::{is_audit_worthy_tool, ToolRegistry};
use serde_json::{json, Value};
use std::sync::Arc;

static ORDERS_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn test_v170_standing_order_tools_registered_and_audited(
) -> Result<(), Box<dyn std::error::Error>> {
    assert!(!is_audit_worthy_tool("orders_list"));
    assert!(is_audit_worthy_tool("orders_create"));
    assert!(is_audit_worthy_tool("orders_run_now"));
    assert!(is_audit_worthy_tool("orders_toggle"));
    assert!(is_audit_worthy_tool("orders_delete"));

    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline);
    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();

    assert!(
        tools.len() >= 59,
        "Expected at least 59 built-in MCP tools, got {}",
        tools.len()
    );
    for expected in [
        "orders_create",
        "orders_list",
        "orders_run_now",
        "orders_toggle",
        "orders_delete",
    ] {
        assert!(
            names.contains(&expected),
            "Missing Standing Orders MCP tool: {expected}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn test_v170_standing_orders_lifecycle_cooldown_and_security(
) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = ORDERS_ENV_LOCK.lock().await;
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let orders_file = tmp.path().join("orders.json");
    std::env::set_var("ISOLINEAR_ORDERS_FILE", &orders_file);

    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline.clone());

    // 1. Reject privileged/mutating check tools
    for bad_tool in ["holodeck_exec", "input_act", "system_session_control"] {
        let bad_res = registry
            .call_tool(
                "orders_create",
                json!({
                    "id": "blocked-order",
                    "name": "Blocked Order",
                    "check": { "kind": "mcp_tool", "tool_name": bad_tool, "arguments": {} },
                    "condition": { "kind": "is_error" },
                    "action": { "kind": "record_alert", "message": "should never fire" }
                }),
            )
            .await;
        assert!(
            bad_res.is_err(),
            "Standing order with mutating tool '{bad_tool}' must be rejected"
        );
    }

    // 2. Create a deterministic Standing Order watching live system_get_health uptime > 0
    let create_res = registry
        .call_tool(
            "orders_create",
            json!({
                "id": "uptime-heartbeat",
                "name": "Uptime Heartbeat Watch",
                "description": "Verifies live system_get_health uptime telemetry",
                "interval_secs": 30,
                "cooldown_secs": 600,
                "check": {
                    "kind": "mcp_tool",
                    "tool_name": "system_get_health",
                    "arguments": {}
                },
                "condition": {
                    "kind": "json_number_gt",
                    "path": "uptime_secs",
                    "threshold": 0.0
                },
                "action": {
                    "kind": "record_alert",
                    "message": "{order_name} fired: {observation}"
                }
            }),
        )
        .await?;
    assert!(!create_res.is_error);
    let created: Value = serde_json::from_str(&create_res.content[0].text)?;
    assert_eq!(created["id"], "uptime-heartbeat");
    assert_eq!(created["enabled"], true);

    // 3. Run immediately -> must trigger, fire action, stamp sha256 verifier digest & timeline event
    let run1 = registry
        .call_tool(
            "orders_run_now",
            json!({ "id": "uptime-heartbeat", "bypass_cooldown": false }),
        )
        .await?;
    assert!(!run1.is_error);
    let out1: Value = serde_json::from_str(&run1.content[0].text)?;
    assert_eq!(out1["triggered"], true);
    assert_eq!(out1["action_fired"], true);
    assert_eq!(out1["status"], "triggered");
    assert!(out1["verifier_digest"]
        .as_str()
        .is_some_and(|s| s.starts_with("sha256:")));

    // Confirm standing_order_triggered was recorded in timeline.db
    let events = timeline.query_events(&TimelineFilter {
        event_type: Some("standing_order_triggered".to_string()),
        ..Default::default()
    })?;
    assert!(!events.is_empty());

    // 4. Second run within cooldown window with bypass_cooldown=false -> suppressed cleanly!
    let run2 = registry
        .call_tool(
            "orders_run_now",
            json!({ "id": "uptime-heartbeat", "bypass_cooldown": false }),
        )
        .await?;
    assert!(!run2.is_error);
    let out2: Value = serde_json::from_str(&run2.content[0].text)?;
    assert_eq!(out2["triggered"], true);
    assert_eq!(out2["action_fired"], false);
    assert_eq!(out2["suppressed_by_cooldown"], true);
    assert_eq!(out2["status"], "suppressed_cooldown");

    // 5. List -> Toggle off -> List -> Delete
    let list1: Value =
        serde_json::from_str(&registry.call_tool("orders_list", json!({})).await?.content[0].text)?;
    assert_eq!(list1["count"], 1);
    assert_eq!(list1["active_count"], 1);

    let toggled: Value = serde_json::from_str(
        &registry
            .call_tool(
                "orders_toggle",
                json!({ "id": "uptime-heartbeat", "enabled": false }),
            )
            .await?
            .content[0]
            .text,
    )?;
    assert_eq!(toggled["enabled"], false);

    let list2: Value =
        serde_json::from_str(&registry.call_tool("orders_list", json!({})).await?.content[0].text)?;
    assert_eq!(list2["active_count"], 0);

    let deleted: Value = serde_json::from_str(
        &registry
            .call_tool("orders_delete", json!({ "id": "uptime-heartbeat" }))
            .await?
            .content[0]
            .text,
    )?;
    assert_eq!(deleted["deleted"], true);

    Ok(())
}
