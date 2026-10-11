use sensor_array::dbus::systemd::find_journalctl_bin;
use sensor_array::media::{find_wpctl_bin, parse_wpctl_volume};
use sensor_array::ToolRegistry;
use serde_json::json;

#[test]
fn test_wpctl_volume_parser_comprehensive_matrix() {
    // Standard volume formats
    assert_eq!(parse_wpctl_volume("Volume: 0.00"), (Some(0.0), Some(false)));
    assert_eq!(
        parse_wpctl_volume("Volume: 0.42"),
        (Some(0.42), Some(false))
    );
    assert_eq!(parse_wpctl_volume("Volume: 1.00"), (Some(1.0), Some(false)));
    assert_eq!(parse_wpctl_volume("Volume: 1.50"), (Some(1.5), Some(false)));

    // Clamping boundaries (> 1.5 and < 0.0)
    assert_eq!(parse_wpctl_volume("Volume: 2.50"), (Some(1.5), Some(false)));
    assert_eq!(
        parse_wpctl_volume("Volume: -0.50"),
        (Some(0.0), Some(false))
    );

    // Muted states
    assert_eq!(
        parse_wpctl_volume("Volume: 0.65 [MUTED]"),
        (Some(0.65), Some(true))
    );
    assert_eq!(
        parse_wpctl_volume("Volume: 0.00 [MUTED]"),
        (Some(0.0), Some(true))
    );

    // Percentage formats
    assert_eq!(parse_wpctl_volume("Volume: 80%"), (Some(0.80), Some(false)));
    assert_eq!(
        parse_wpctl_volume("Volume: 100% [MUTED]"),
        (Some(1.0), Some(true))
    );
    assert_eq!(
        parse_wpctl_volume("Volume: 120%"),
        (Some(1.20), Some(false))
    );

    // Multiline / Extra whitespace
    assert_eq!(
        parse_wpctl_volume("\n   Volume: 0.70 [MUTED] \n"),
        (Some(0.70), Some(true))
    );

    // Degraded / Malformed outputs
    assert_eq!(parse_wpctl_volume(""), (None, None));
    assert_eq!(parse_wpctl_volume("   \n\t"), (None, None));
    assert_eq!(
        parse_wpctl_volume("Error: no sink found"),
        (None, Some(false))
    );
}

#[test]
fn test_wpctl_bin_resolution_environment_override() {
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let fake_wpctl = temp_dir.path().join("wpctl");
    std::fs::write(&fake_wpctl, "#!/bin/sh\necho ok").expect("Failed to write fake binary");

    std::env::set_var("WPCTL_BIN", &fake_wpctl);
    let resolved = find_wpctl_bin();
    assert_eq!(resolved.as_ref(), Some(&fake_wpctl));

    std::env::remove_var("WPCTL_BIN");
}

#[test]
fn test_journalctl_bin_resolution_environment_override() {
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let fake_journalctl = temp_dir.path().join("journalctl");
    std::fs::write(&fake_journalctl, "#!/bin/sh\necho ok").expect("Failed to write fake binary");

    std::env::set_var("JOURNALCTL_BIN", &fake_journalctl);
    let resolved = find_journalctl_bin();
    assert_eq!(resolved.as_ref(), Some(&fake_journalctl));

    std::env::remove_var("JOURNALCTL_BIN");
}

#[tokio::test]
async fn test_journalctl_dbus_diagnostic_fallback() {
    let systemd = match sensor_array::dbus::SystemdClient::new().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Skipping systemd test (D-Bus unavailable): {e}");
            return;
        }
    };

    // Point JOURNALCTL_BIN to an invalid binary so journalctl execution fails
    std::env::set_var("JOURNALCTL_BIN", "/nonexistent/path/to/journalctl");

    let logs = systemd
        .get_unit_logs(
            sensor_array::dbus::SystemdScope::System,
            "systemd-journald.service",
            5,
        )
        .await
        .expect("get_unit_logs with D-Bus fallback should succeed");

    std::env::remove_var("JOURNALCTL_BIN");

    assert!(!logs.is_empty(), "Should return fallback diagnostic lines");
    assert!(
        logs[0].contains("[systemd D-Bus] Unit 'systemd-journald.service'"),
        "Expected D-Bus fallback header, got: {:?}",
        logs[0]
    );
}

#[tokio::test]
async fn test_in_process_holodeck_exec_via_registry() {
    let registry = match ToolRegistry::new().await {
        Ok(r) => r,
        Err(e) => {
            // In headless/container test environments without system D-Bus, skip live daemon init
            eprintln!("Skipping live ToolRegistry execution (no D-Bus): {e}");
            return;
        }
    };

    let result = registry
        .call_tool(
            "holodeck_exec",
            json!({
                "command": ["echo", "isolinear_in_process_test"]
            }),
        )
        .await
        .expect("holodeck_exec tool call failed");

    let text = result
        .content
        .first()
        .map(|c| c.text.as_str())
        .unwrap_or("");

    if holodeck::discover_bwrap().is_ok() {
        assert!(
            !result.is_error,
            "Tool execution should succeed when bwrap is present: {text}"
        );
        assert!(
            text.contains("isolinear_in_process_test"),
            "Output should contain expected string, got: {text}"
        );
    } else {
        assert!(
            result.is_error,
            "Tool execution should return error when bwrap is not installed"
        );
        assert!(
            text.contains("Bubblewrap binary not found"),
            "Expected BubblewrapNotFound error, got: {text}"
        );
    }
}
