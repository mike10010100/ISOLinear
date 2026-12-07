//! Integration tests for Phase 1 OS Dials exposed by `sensor-array`:
//! - Display brightness (`display_get_brightness`, `display_set_brightness`)
//! - Bluetooth (`bluetooth_get_status`, `bluetooth_control`)
//! - System health & thermals (`system_get_health`) and `system_session_control`
//! - Notifications & clipboard (`notify_send`, `clipboard_get`, `clipboard_set`)

use sensor_array::{is_audit_worthy_tool, TimelineStore, ToolRegistry};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_phase1_os_dial_tools_registered_and_audit_classified() {
    let Ok(registry) = ToolRegistry::new().await else {
        // Headless environment without system D-Bus
        return;
    };
    let registry =
        registry.with_timeline(Arc::new(TimelineStore::open_in_memory().expect("in-mem")));

    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();

    for expected in [
        "display_get_brightness",
        "display_set_brightness",
        "bluetooth_get_status",
        "bluetooth_control",
        "system_get_health",
        "system_session_control",
        "notify_send",
        "clipboard_get",
        "clipboard_set",
    ] {
        assert!(
            names.contains(&expected),
            "Expected Phase 1 MCP tool '{expected}' to be registered; found: {names:?}"
        );
    }

    // Read-only telemetry dials must NOT pollute Universal Memory
    assert!(!is_audit_worthy_tool("display_get_brightness"));
    assert!(!is_audit_worthy_tool("bluetooth_get_status"));
    assert!(!is_audit_worthy_tool("system_get_health"));
    assert!(!is_audit_worthy_tool("clipboard_get"));

    // Mutating OS dials MUST be auto-audited
    assert!(is_audit_worthy_tool("display_set_brightness"));
    assert!(is_audit_worthy_tool("bluetooth_control"));
    assert!(is_audit_worthy_tool("system_session_control"));
    assert!(is_audit_worthy_tool("notify_send"));
    assert!(is_audit_worthy_tool("clipboard_set"));

    // Call `system_get_health` live via MCP registry and verify structured JSON metrics
    let health_res = registry
        .call_tool("system_get_health", json!({}))
        .await
        .expect("system_get_health must succeed on Linux");
    assert!(!health_res.is_error);
    let parsed: serde_json::Value =
        serde_json::from_str(&health_res.content[0].text).expect("valid JSON");
    assert!(
        parsed
            .get("uptime_secs")
            .and_then(serde_json::Value::as_u64)
            .is_some(),
        "Expected uptime_secs from /proc/uptime: {parsed}"
    );
    assert!(
        parsed
            .get("memory")
            .and_then(|m| m.get("total_mb"))
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|mb| mb > 0),
        "Expected non-zero total_mb from /proc/meminfo: {parsed}"
    );

    // Call `display_get_brightness` live — must return structured JSON even if no backlight hardware
    let bri_res = registry
        .call_tool("display_get_brightness", json!({}))
        .await
        .expect("display_get_brightness must succeed cleanly");
    assert!(!bri_res.is_error);
    let bri_json: serde_json::Value =
        serde_json::from_str(&bri_res.content[0].text).expect("valid JSON");
    assert!(bri_json
        .get("available")
        .and_then(serde_json::Value::as_bool)
        .is_some());

    // Call `system_session_control` reboot WITHOUT confirm=true -> must fail closed!
    let reboot_denied = registry
        .call_tool("system_session_control", json!({ "action": "reboot" }))
        .await;
    assert!(
        reboot_denied.is_err(),
        "reboot without confirm=true must be rejected"
    );

    // Call `display_set_brightness` with missing percentage/delta -> must fail closed!
    let bad_bri = registry
        .call_tool("display_set_brightness", json!({}))
        .await;
    assert!(
        bad_bri.is_err(),
        "display_set_brightness without percentage or delta must be rejected"
    );
}
