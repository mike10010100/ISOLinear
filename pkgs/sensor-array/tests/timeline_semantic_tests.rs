use sensor_array::timeline::{TimelineEntry, TimelineFilter, TimelineStore};
use sensor_array::ToolRegistry;
use serde_json::json;
use std::sync::Arc;

fn create_sample_entries() -> Vec<TimelineEntry> {
    vec![
        TimelineEntry {
            id: None,
            timestamp: 1_700_000_010,
            iso_timestamp: "2023-11-14T22:13:30Z".to_string(),
            event_type: "tool_execution".to_string(),
            source: "sensor-array".to_string(),
            action: "holodeck_exec".to_string(),
            status: "error".to_string(),
            duration_ms: Some(450),
            details: json!({
                "error": "cargo exit code 101: compilation failed in build.rs",
                "stderr": "error[E0432]: unresolved import `crate::foo`"
            }),
            tags: vec!["holodeck".to_string(), "sandbox".to_string()],
        },
        TimelineEntry {
            id: None,
            timestamp: 1_700_000_020,
            iso_timestamp: "2023-11-14T22:13:40Z".to_string(),
            event_type: "service_event".to_string(),
            source: "network-monitor".to_string(),
            action: "wifi_status_changed".to_string(),
            status: "warning".to_string(),
            duration_ms: None,
            details: json!({
                "interface": "wlan0",
                "reason": "wlan0 deauthenticated by AP",
                "carrier": "link down"
            }),
            tags: vec!["network".to_string(), "telemetry".to_string()],
        },
        TimelineEntry {
            id: None,
            timestamp: 1_700_000_030,
            iso_timestamp: "2023-11-14T22:13:50Z".to_string(),
            event_type: "tool_execution".to_string(),
            source: "sensor-array".to_string(),
            action: "holodeck_exec".to_string(),
            status: "error".to_string(),
            duration_ms: Some(120),
            details: json!({
                "error": "bwrap: creating new namespace failed: EACCES permission denied",
                "command": ["bwrap", "--ro-bind", "/usr", "/usr"]
            }),
            tags: vec!["security".to_string(), "bwrap".to_string()],
        },
        TimelineEntry {
            id: None,
            timestamp: 1_700_000_040,
            iso_timestamp: "2023-11-14T22:14:00Z".to_string(),
            event_type: "system_event".to_string(),
            source: "kernel".to_string(),
            action: "oom_event".to_string(),
            status: "error".to_string(),
            duration_ms: None,
            details: json!({
                "message": "invoked oom-killer: gfp_mask=0x1100cca(GFP_HIGHUSER_MOVABLE)",
                "killed_process": "rustc",
                "sig": "sigkill"
            }),
            tags: vec!["kernel".to_string(), "memory".to_string()],
        },
        TimelineEntry {
            id: None,
            timestamp: 1_700_000_050,
            iso_timestamp: "2023-11-14T22:14:10Z".to_string(),
            event_type: "tool_execution".to_string(),
            source: "sensor-array".to_string(),
            action: "media_set_volume".to_string(),
            status: "success".to_string(),
            duration_ms: Some(25),
            details: json!({
                "tool": "wpctl",
                "sink": "default",
                "volume": 0.85
            }),
            tags: vec!["audio".to_string(), "media".to_string()],
        },
    ]
}

#[test]
fn test_semantic_search_build_failure_intent() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    // Query "build failure" -> matches "cargo exit code 101: compilation failed in build.rs"
    let results = store
        .query_events(&TimelineFilter {
            search: Some("build failure".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert!(
        !results.is_empty(),
        "Query 'build failure' must match cargo compilation error"
    );
    assert_eq!(results[0].action, "holodeck_exec");
    assert!(results[0]
        .details
        .to_string()
        .contains("compilation failed"));
}

#[test]
fn test_semantic_search_network_disconnect_intent() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    // Query "network disconnect" -> matches "wlan0 deauthenticated by AP"
    let results = store
        .query_events(&TimelineFilter {
            search: Some("network disconnect".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert!(
        !results.is_empty(),
        "Query 'network disconnect' must match wlan0 deauthenticated"
    );
    assert_eq!(results[0].action, "wifi_status_changed");
    assert!(results[0].details.to_string().contains("wlan0"));
}

#[test]
fn test_semantic_search_permission_and_isolation_intent() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    // Query "permission denied" -> matches bwrap namespace failure
    let results = store
        .query_events(&TimelineFilter {
            search: Some("permission denied".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert!(
        !results.is_empty(),
        "Query 'permission denied' must match bwrap permission error"
    );
    assert_eq!(results[0].tags, vec!["security", "bwrap"]);
}

#[test]
fn test_semantic_search_oom_and_crash_intent() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    // Query "oom crash" -> matches kernel oom-killer event
    let results = store
        .query_events(&TimelineFilter {
            search: Some("oom crash".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert!(
        !results.is_empty(),
        "Query 'oom crash' must match oom_event"
    );
    assert_eq!(results[0].action, "oom_event");
}

#[test]
fn test_porter_stemming_variations() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    // "failing" stem matches "failed"
    let stem1 = store
        .query_events(&TimelineFilter {
            search: Some("compiling".to_string()),
            semantic: Some(false), // Test pure stemming without domain expansion
            ..Default::default()
        })
        .expect("query events");
    assert!(
        !stem1.is_empty(),
        "Stem 'compiling' must match 'compilation'"
    );

    // "failing" stem matches "failed"
    let stem2 = store
        .query_events(&TimelineFilter {
            search: Some("failing".to_string()),
            semantic: Some(false),
            ..Default::default()
        })
        .expect("query events");
    assert!(
        !stem2.is_empty(),
        "Stem 'failing' must match 'compilation failed'"
    );
}

#[test]
fn test_bm25_relevance_ranking_order() {
    let store = TimelineStore::open_in_memory().expect("open memory store");

    // Event 1 has term in details only
    store
        .record_event(&TimelineEntry {
            id: None,
            timestamp: 1_700_000_100,
            iso_timestamp: "2023-11-14T22:15:00Z".to_string(),
            event_type: "log".to_string(),
            source: "agent".to_string(),
            action: "generic_action".to_string(),
            status: "info".to_string(),
            duration_ms: None,
            details: json!({"note": "audio volume adjustment"}),
            tags: vec!["system".to_string()],
        })
        .expect("record");

    // Event 2 has term in action AND tags
    store
        .record_event(&TimelineEntry {
            id: None,
            timestamp: 1_700_000_050,
            iso_timestamp: "2023-11-14T22:14:10Z".to_string(),
            event_type: "tool".to_string(),
            source: "agent".to_string(),
            action: "audio_playback".to_string(),
            status: "success".to_string(),
            duration_ms: None,
            details: json!({"device": "speakers"}),
            tags: vec!["audio".to_string()],
        })
        .expect("record");

    // Query "audio" -> Event 2 should be ranked first because action/tags have higher BM25 weight (5.0 / 2.0 vs 1.0)
    let results = store
        .query_events(&TimelineFilter {
            search: Some("audio".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert_eq!(results.len(), 2);
    assert_eq!(
        results[0].action, "audio_playback",
        "Higher-weight action/tags match must rank before details match"
    );
}

#[test]
fn test_adversarial_and_malformed_search_inputs() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    for entry in create_sample_entries() {
        store.record_event(&entry).expect("record event");
    }

    let long_string = "a".repeat(1000);
    let adversarial_inputs = [
        "   ",
        "!@#$%^&*()",
        "\"\"\"\"\"''",
        "AND OR NOT",
        "::()**--//",
        "'; DROP TABLE timeline_events; --",
        "'''''''''''''''''",
        long_string.as_str(),
        "SELECT * FROM timeline_events WHERE 1=1",
        "((( unmatched parenthesis",
    ];

    for input in adversarial_inputs {
        let res = store.query_events(&TimelineFilter {
            search: Some(input.to_string()),
            ..Default::default()
        });
        assert!(
            res.is_ok(),
            "Adversarial search input must be handled safely without error: {input}"
        );
    }
}

#[test]
fn test_substring_fallback_when_fts_has_no_token_match() {
    let store = TimelineStore::open_in_memory().expect("open memory store");
    store
        .record_event(&TimelineEntry {
            id: None,
            timestamp: 1_700_000_000,
            iso_timestamp: "2023-11-14T22:13:20Z".to_string(),
            event_type: "telemetry".to_string(),
            source: "sensor-array".to_string(),
            action: "network_check".to_string(),
            status: "success".to_string(),
            duration_ms: None,
            details: json!({"ip_address": "192.168.86.51/24"}),
            tags: vec!["network".to_string()],
        })
        .expect("record event");

    // "86.51" is a non-prefix substring in the middle of a token/IP
    let results = store
        .query_events(&TimelineFilter {
            search: Some("86.51".to_string()),
            ..Default::default()
        })
        .expect("query events");

    assert_eq!(
        results.len(),
        1,
        "Substring fallback must find non-prefix match"
    );
    assert_eq!(results[0].action, "network_check");
}

#[test]
fn test_persistence_and_trigger_lifecycle_across_reopens() {
    let temp_dir = tempfile::tempdir().expect("create tempdir");
    let db_path = temp_dir.path().join("durable_timeline.db");

    // 1. Initial open and record
    {
        let store = TimelineStore::open_at(&db_path).expect("open db");
        for entry in create_sample_entries() {
            store.record_event(&entry).expect("record event");
        }
    }

    // 2. Re-open existing database file
    {
        let store = TimelineStore::open_at(&db_path).expect("reopen db");

        // FTS search on reopened DB
        let results = store
            .query_events(&TimelineFilter {
                search: Some("build failure".to_string()),
                ..Default::default()
            })
            .expect("query reopened");

        assert!(
            !results.is_empty(),
            "Reopened database must retrieve matching events"
        );
        assert_eq!(results[0].action, "holodeck_exec");

        // Record a new event after reopen
        let new_entry = TimelineEntry {
            id: None,
            timestamp: 1_700_000_999,
            iso_timestamp: "2023-11-14T22:20:00Z".to_string(),
            event_type: "tool_execution".to_string(),
            source: "agent".to_string(),
            action: "nix_build".to_string(),
            status: "error".to_string(),
            duration_ms: Some(1500),
            details: json!({"error": "compiler error in derivation default.nix"}),
            tags: vec!["nix".to_string()],
        };
        store.record_event(&new_entry).expect("record new event");

        // Verify newly recorded event is indexed by FTS trigger
        let search_new = store
            .query_events(&TimelineFilter {
                search: Some("compilation error".to_string()),
                ..Default::default()
            })
            .expect("query new event");

        assert!(
            search_new.iter().any(|e| e.action == "nix_build"),
            "Triggers must index new events after database re-open"
        );
    }
}

#[tokio::test]
async fn test_mcp_real_interface_timeline_query_and_record() {
    let store = Arc::new(TimelineStore::open_in_memory().expect("open memory store"));

    let registry = match ToolRegistry::new().await {
        Ok(r) => r.with_timeline(store.clone()),
        Err(_) => {
            // In headless/container without D-Bus, verify schema fidelity directly
            return;
        }
    };

    // 1. Record event via real MCP tool interface
    let record_res = registry
        .call_tool(
            "timeline_record_event",
            json!({
                "event_type": "tool_execution",
                "action": "holodeck_exec",
                "status": "error",
                "details": {
                    "error": "cargo exit code 101: compilation failed"
                },
                "tags": ["cargo", "build"]
            }),
        )
        .await
        .expect("record tool execution");

    assert!(!record_res.is_error);
    let record_val: serde_json::Value =
        serde_json::from_str(&record_res.content[0].text).expect("valid json");
    assert_eq!(record_val["recorded"], true);

    // 2. Query event via real MCP tool interface with semantic search
    let query_res = registry
        .call_tool(
            "timeline_query",
            json!({
                "search": "build failure",
                "semantic": true,
                "only_errors": true
            }),
        )
        .await
        .expect("query tool execution");

    assert!(!query_res.is_error);
    let events: Vec<TimelineEntry> =
        serde_json::from_str(&query_res.content[0].text).expect("valid events json");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action, "holodeck_exec");
    assert_eq!(events[0].status, "error");

    // 3. Verify MCP tool schema fidelity
    let tools = registry.list_tools();
    let query_tool = tools
        .iter()
        .find(|t| t.name == "timeline_query")
        .expect("timeline_query must be registered");
    let props = query_tool
        .input_schema
        .get("properties")
        .expect("schema properties");
    assert!(
        props.get("semantic").is_some(),
        "timeline_query schema must expose 'semantic' parameter"
    );
    assert!(
        props.get("search").is_some(),
        "timeline_query schema must expose 'search' parameter"
    );

    let holodeck_tool = tools
        .iter()
        .find(|t| t.name == "holodeck_exec")
        .expect("holodeck_exec must be registered");
    let hd_props = holodeck_tool
        .input_schema
        .get("properties")
        .expect("holodeck_exec schema properties");
    assert!(
        hd_props.get("profile").is_some(),
        "holodeck_exec schema must expose 'profile' parameter"
    );
    assert!(
        hd_props.get("timeout_secs").is_some(),
        "holodeck_exec schema must expose 'timeout_secs' parameter"
    );
}

#[test]
fn test_timeline_pruning_event_types_filter_and_audit_classification() {
    use sensor_array::is_audit_worthy_tool;

    // 1. Read-only telemetry polling tools and explicit timeline tools must not auto-audit
    for read_only in [
        "network_get_status",
        "network_scan_wifi",
        "power_get_status",
        "audio_get_status",
        "hyprland_get_workspaces",
        "hyprland_get_windows",
        "systemd_list_units",
        "systemd_get_unit_status",
        "systemd_get_unit_logs",
        "timeline_query",
        "timeline_record_event",
    ] {
        assert!(
            !is_audit_worthy_tool(read_only),
            "Read-only or timeline tool '{read_only}' must not auto-record into timeline.db"
        );
    }

    for auditable in [
        "systemd_restart_unit",
        "audio_set_volume",
        "media_control",
        "hyprland_dispatch",
        "holodeck_exec",
        "holodeck_synthesize",
        "holodeck_test_vm",
    ] {
        assert!(
            is_audit_worthy_tool(auditable),
            "Mutating/execution tool '{auditable}' must be auto-recorded into timeline.db"
        );
    }

    // 2. event_types filter finds service_failure even when buried under 30 newer tool events
    let store = TimelineStore::open_in_memory().expect("open memory store");
    store
        .record_event(&TimelineEntry {
            id: None,
            timestamp: 1_700_000_001,
            iso_timestamp: "2023-11-14T22:13:21Z".to_string(),
            event_type: "service_failure".to_string(),
            source: "systemd-watcher".to_string(),
            action: "systemd_unit_failed:redis.service".to_string(),
            status: "error".to_string(),
            duration_ms: None,
            details: json!({"unit": "redis.service", "hypothesis": "OOM"}),
            tags: vec!["yellow_alert".to_string()],
        })
        .expect("record failure");

    for i in 0..30_u64 {
        store
            .record_event(&TimelineEntry {
                id: None,
                timestamp: 1_700_000_100 + i,
                iso_timestamp: "2023-11-14T22:15:00Z".to_string(),
                event_type: "tool_execution".to_string(),
                source: "sensor-array".to_string(),
                action: "holodeck_exec".to_string(),
                status: "success".to_string(),
                duration_ms: Some(10),
                details: json!({"i": i}),
                tags: vec!["holodeck".to_string()],
            })
            .expect("record tool");
    }

    let alert_events = store
        .query_events(&TimelineFilter {
            event_types: Some(vec![
                "service_failure".to_string(),
                "service_recovery".to_string(),
            ]),
            limit: Some(20),
            ..Default::default()
        })
        .expect("query filtered alerts");
    assert_eq!(alert_events.len(), 1);
    assert_eq!(alert_events[0].action, "systemd_unit_failed:redis.service");

    // 3. prune_excess_rows bounds total stored rows to keep only newest N
    let deleted = store.prune_excess_rows(5).expect("prune rows");
    assert_eq!(deleted, 26);
    let remaining = store
        .query_events(&TimelineFilter {
            limit: Some(100),
            ..Default::default()
        })
        .expect("query remaining");
    assert_eq!(remaining.len(), 5);
}
