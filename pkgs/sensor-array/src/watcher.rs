//! Background systemd D-Bus failure watcher for Universal Memory (Layer 5).
//!
//! Continuously monitors `org.freedesktop.systemd1` across system and user scopes,
//! automatically recording service failures and recoveries into `TimelineStore`
//! without requiring manual human or agent polling.

use crate::dbus::{SystemdScope, UnitSummary};
use crate::timeline::{format_iso_timestamp, now_epoch_secs, TimelineEntry, TimelineStore};
use crate::tools::ToolRegistry;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

/// Processes a snapshot of systemd units for a given scope, recording newly failed
/// units and recovered units into `TimelineStore`.
///
/// Returns the number of newly detected unit failures recorded in this pass.
pub fn process_unit_snapshot<S: std::hash::BuildHasher>(
    timeline: &TimelineStore,
    scope: SystemdScope,
    units: &[UnitSummary],
    known_failed: &mut HashSet<String, S>,
    recent_logs: Option<&[String]>,
) -> usize {
    let scope_str = match scope {
        SystemdScope::System => "system",
        SystemdScope::User => "user",
    };

    let mut newly_failed = 0;
    let mut current_failed_keys = HashSet::new();

    for unit in units {
        let key = format!("{scope_str}:{}", unit.name);
        if unit.active_state == "failed" {
            current_failed_keys.insert(key.clone());
            if known_failed.insert(key) {
                let now = now_epoch_secs();
                let log_excerpt = recent_logs.map_or_else(
                    || {
                        format!(
                            "Unit {} entered failed state ({})",
                            unit.name, unit.sub_state
                        )
                    },
                    |l| l.join("\n"),
                );

                let entry = TimelineEntry {
                    id: None,
                    timestamp: now,
                    iso_timestamp: format_iso_timestamp(now),
                    event_type: "service_failure".to_string(),
                    source: "systemd-watcher".to_string(),
                    action: format!("systemd_unit_failed:{}", unit.name),
                    status: "error".to_string(),
                    duration_ms: None,
                    details: json!({
                        "unit": unit.name,
                        "scope": scope_str,
                        "active_state": unit.active_state,
                        "sub_state": unit.sub_state,
                        "description": unit.description,
                        "error": format!("Systemd unit '{}' ({scope_str}) failed (sub-state: {})", unit.name, unit.sub_state),
                        "output": log_excerpt,
                    }),
                    tags: vec![
                        "systemd".to_string(),
                        "service".to_string(),
                        "failure".to_string(),
                        scope_str.to_string(),
                        unit.name.clone(),
                    ],
                };
                if timeline.record_event(&entry).is_ok() {
                    newly_failed += 1;
                }
            }
        }
    }

    // Detect units that were previously failed and have now recovered
    let prefix = format!("{scope_str}:");
    let recovered: Vec<String> = known_failed
        .iter()
        .filter(|k| k.starts_with(&prefix) && !current_failed_keys.contains(*k))
        .cloned()
        .collect();

    for key in recovered {
        known_failed.remove(&key);
        let unit_name = key.strip_prefix(&prefix).unwrap_or(&key);
        let now = now_epoch_secs();
        let _ = timeline.record_event(&TimelineEntry {
            id: None,
            timestamp: now,
            iso_timestamp: format_iso_timestamp(now),
            event_type: "service_recovery".to_string(),
            source: "systemd-watcher".to_string(),
            action: format!("systemd_unit_recovered:{unit_name}"),
            status: "info".to_string(),
            duration_ms: None,
            details: json!({
                "unit": unit_name,
                "scope": scope_str,
                "summary": format!("Systemd unit '{unit_name}' ({scope_str}) recovered from failed state"),
            }),
            tags: vec![
                "systemd".to_string(),
                "service".to_string(),
                "recovery".to_string(),
                scope_str.to_string(),
            ],
        });
    }

    newly_failed
}

/// Scans both system and user systemd scopes once and records any newly failed units.
pub async fn scan_and_record_failed_units<S: std::hash::BuildHasher>(
    registry: &ToolRegistry,
    known_failed: &mut HashSet<String, S>,
) -> usize {
    let mut recorded = 0;

    for scope in [SystemdScope::System, SystemdScope::User] {
        if let Ok(units) = registry.systemd().list_units(scope).await {
            recorded +=
                process_unit_snapshot(registry.timeline(), scope, &units, known_failed, None);
        }
    }

    recorded
}

/// Spawns the ambient systemd unit failure watcher loop.
#[must_use]
pub fn spawn_systemd_failure_watcher(
    registry: Arc<ToolRegistry>,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        info!("Starting ambient systemd D-Bus failure watcher for Universal Memory");
        let mut known_failed = HashSet::new();
        let mut interval = tokio::time::interval(Duration::from_secs(15));

        loop {
            tokio::select! {
                () = cancel.cancelled() => {
                    debug!("Stopping ambient systemd failure watcher");
                    break;
                }
                _ = interval.tick() => {
                    let count = scan_and_record_failed_units(&registry, &mut known_failed).await;
                    if count > 0 {
                        info!("Recorded {count} newly failed systemd unit(s) into Universal Memory");
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::TimelineFilter;

    #[test]
    fn test_process_unit_snapshot_records_and_deduplicates_failures(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let store = TimelineStore::open_in_memory()?;
        let mut known_failed = HashSet::new();

        let units = vec![
            UnitSummary {
                name: "nginx.service".to_string(),
                description: "Nginx Web Server".to_string(),
                load_state: "loaded".to_string(),
                active_state: "failed".to_string(),
                sub_state: "failed".to_string(),
                unit_path: "/org/freedesktop/systemd1/unit/nginx_2eservice".to_string(),
            },
            UnitSummary {
                name: "sshd.service".to_string(),
                description: "OpenSSH Daemon".to_string(),
                load_state: "loaded".to_string(),
                active_state: "active".to_string(),
                sub_state: "running".to_string(),
                unit_path: "/org/freedesktop/systemd1/unit/sshd_2eservice".to_string(),
            },
        ];

        // First scan: nginx.service failure should be recorded
        let count1 = process_unit_snapshot(
            &store,
            SystemdScope::System,
            &units,
            &mut known_failed,
            Some(&["nginx: [emerg] bind() to 0.0.0.0:80 failed".to_string()]),
        );
        assert_eq!(count1, 1);

        // Second scan with identical state: should deduplicate and record 0
        let count2 = process_unit_snapshot(
            &store,
            SystemdScope::System,
            &units,
            &mut known_failed,
            None,
        );
        assert_eq!(count2, 0);

        // Verify event in store
        let events = store.query_events(&TimelineFilter {
            only_errors: true,
            ..Default::default()
        })?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "systemd_unit_failed:nginx.service");

        // Third scan: nginx.service recovers
        let recovered_units = vec![UnitSummary {
            name: "nginx.service".to_string(),
            description: "Nginx Web Server".to_string(),
            load_state: "loaded".to_string(),
            active_state: "active".to_string(),
            sub_state: "running".to_string(),
            unit_path: "/org/freedesktop/systemd1/unit/nginx_2eservice".to_string(),
        }];
        let count3 = process_unit_snapshot(
            &store,
            SystemdScope::System,
            &recovered_units,
            &mut known_failed,
            None,
        );
        assert_eq!(count3, 0);
        assert_eq!(known_failed.len(), 0);

        // Fourth scan: nginx.service fails again -> recorded again!
        let count4 = process_unit_snapshot(
            &store,
            SystemdScope::System,
            &units,
            &mut known_failed,
            None,
        );
        assert_eq!(count4, 1);

        Ok(())
    }
}
