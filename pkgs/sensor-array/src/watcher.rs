//! Background systemd D-Bus failure watcher and Proactive "Yellow Alert" diagnostic engine (Layer 5).
//!
//! Continuously monitors `org.freedesktop.systemd1` across system and user scopes,
//! automatically capturing crash logs, synthesizing root-cause hypotheses, and recording
//! `yellow_alert` service failures and recoveries into `TimelineStore`.

use crate::dbus::{SystemdScope, UnitSummary};
use crate::timeline::{format_iso_timestamp, now_epoch_secs, TimelineEntry, TimelineStore};
use crate::tools::ToolRegistry;
use futures_util::StreamExt;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};
use zbus::{Connection, MatchRule, MessageStream};

/// Synthesizes a structured root-cause hypothesis and recommended remediation
/// from a failed unit's sub-state and recent journal/D-Bus diagnostic output.
#[must_use]
pub fn diagnose_unit_failure(
    unit_name: &str,
    sub_state: &str,
    log_excerpt: &str,
) -> (String, String) {
    let lower = log_excerpt.to_lowercase();

    if lower.contains("address already in use") || lower.contains("bind()") {
        (
            format!("Socket bind conflict in '{unit_name}' (address/port already in use)"),
            format!("Release conflicting port binding and restart `{unit_name}` via D-Bus"),
        )
    } else if lower.contains("permission denied") || lower.contains("eacces") {
        (
            format!("Filesystem or capability permission denial (EACCES) in '{unit_name}'"),
            format!("Verify service RuntimeDirectory/ReadWritePaths and restart `{unit_name}`"),
        )
    } else if lower.contains("out of memory")
        || lower.contains("oom-kill")
        || sub_state == "oom-kill"
    {
        (
            format!("Unit '{unit_name}' terminated by kernel OOM killer"),
            format!("Restart `{unit_name}` and inspect MemoryMax resource limits"),
        )
    } else if lower.contains("no such file or directory") || lower.contains("enoent") {
        (
            format!("Missing runtime path or configuration artifact (ENOENT) for '{unit_name}'"),
            format!("Verify declarative NixOS service paths and restart `{unit_name}`"),
        )
    } else {
        (
            format!("Service '{unit_name}' entered failed state (sub-state: {sub_state})"),
            format!(
                "Dispatch transactional restart of `{unit_name}` via systemd D-Bus and verify health"
            ),
        )
    }
}

/// Processes a snapshot of systemd units for a given scope, recording newly failed
/// units (with Yellow Alert root-cause diagnostics) and recovered units into `TimelineStore`.
///
/// Returns the number of newly detected unit failures recorded in this pass.
pub fn process_unit_snapshot<S: std::hash::BuildHasher>(
    timeline: &TimelineStore,
    scope: SystemdScope,
    units: &[UnitSummary],
    known_failed: &mut HashSet<String, S>,
    recent_logs: Option<&[String]>,
) -> usize {
    process_unit_snapshot_with_log_map::<S, std::collections::hash_map::RandomState>(
        timeline,
        scope,
        units,
        known_failed,
        recent_logs,
        None,
    )
}

/// Processes a snapshot of systemd units for a given scope using an optional per-unit log map,
/// ensuring multiple simultaneously failing units each retain their own diagnostic journal logs.
pub fn process_unit_snapshot_with_log_map<S: std::hash::BuildHasher, M: std::hash::BuildHasher>(
    timeline: &TimelineStore,
    scope: SystemdScope,
    units: &[UnitSummary],
    known_failed: &mut HashSet<String, S>,
    fallback_logs: Option<&[String]>,
    per_unit_logs: Option<&HashMap<String, Vec<String>, M>>,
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
                let unit_specific_logs = per_unit_logs
                    .and_then(|m| m.get(&unit.name))
                    .map(Vec::as_slice)
                    .or(fallback_logs);
                let log_excerpt = unit_specific_logs.map_or_else(
                    || {
                        format!(
                            "Unit {} entered failed state ({})",
                            unit.name, unit.sub_state
                        )
                    },
                    |l| l.join("\n"),
                );

                let (hypothesis, remediation) =
                    diagnose_unit_failure(&unit.name, &unit.sub_state, &log_excerpt);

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
                        "alert_level": "yellow",
                        "unit": unit.name,
                        "scope": scope_str,
                        "active_state": unit.active_state,
                        "sub_state": unit.sub_state,
                        "description": unit.description,
                        "hypothesis": hypothesis,
                        "remediation": remediation,
                        "recommended_action": "restart_systemd_unit",
                        "error": format!("Systemd unit '{}' ({scope_str}) failed (sub-state: {})", unit.name, unit.sub_state),
                        "output": log_excerpt,
                    }),
                    tags: vec![
                        "systemd".to_string(),
                        "service".to_string(),
                        "failure".to_string(),
                        "yellow_alert".to_string(),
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
                "alert_level": "nominal",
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

/// Scans both system and user systemd scopes once, automatically fetching crash logs
/// for any newly failed unit and recording Yellow Alert diagnostics into `TimelineStore`.
pub async fn scan_and_record_failed_units<S: std::hash::BuildHasher>(
    registry: &ToolRegistry,
    known_failed: &mut HashSet<String, S>,
) -> usize {
    let mut recorded = 0;

    for scope in [SystemdScope::System, SystemdScope::User] {
        let scope_str = match scope {
            SystemdScope::System => "system",
            SystemdScope::User => "user",
        };
        if let Ok(units) = registry.systemd().list_units(scope).await {
            // Fetch distinct journal logs for each newly failed unit in this scope
            let mut per_unit_logs: HashMap<String, Vec<String>> = HashMap::new();
            for u in &units {
                if u.active_state == "failed" {
                    let key = format!("{scope_str}:{}", u.name);
                    if !known_failed.contains(&key) {
                        if let Ok(logs) = registry.systemd().get_unit_logs(scope, &u.name, 15).await
                        {
                            per_unit_logs.insert(u.name.clone(), logs);
                        }
                    }
                }
            }

            recorded += process_unit_snapshot_with_log_map(
                registry.timeline(),
                scope,
                &units,
                known_failed,
                None,
                Some(&per_unit_logs),
            );
        }
    }

    recorded
}

async fn subscribe_systemd_signals(conn: &Connection) -> Option<MessageStream> {
    // Ask systemd Manager to emit unit/job signals on this D-Bus connection.
    let _ = conn
        .call_method(
            Some("org.freedesktop.systemd1"),
            "/org/freedesktop/systemd1",
            Some("org.freedesktop.systemd1.Manager"),
            "Subscribe",
            &(),
        )
        .await;

    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.systemd1")
        .interface("org.freedesktop.systemd1.Manager")
        .member("JobRemoved")
        .build()
        .ok()?;

    MessageStream::for_match_rule(rule, conn, std::num::NonZeroUsize::new(32))
        .await
        .ok()
}

/// Spawns the event-driven ambient systemd unit failure watcher loop.
///
/// Subscribes directly to `org.freedesktop.systemd1.Manager` `JobRemoved` D-Bus signals
/// on both system and user buses for immediate Yellow Alert detection, backed by a
/// 30-second safety-net sweep.
#[must_use]
pub fn spawn_systemd_failure_watcher(
    registry: Arc<ToolRegistry>,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        info!("Starting event-driven systemd D-Bus failure watcher for Universal Memory");
        let mut known_failed = HashSet::new();

        let mut sys_stream = if let Ok(conn) = Connection::system().await {
            subscribe_systemd_signals(&conn).await
        } else {
            None
        };
        let mut user_stream = if let Ok(conn) = Connection::session().await {
            subscribe_systemd_signals(&conn).await
        } else {
            None
        };

        // Initial baseline scan
        let init_count = scan_and_record_failed_units(&registry, &mut known_failed).await;
        if init_count > 0 {
            info!("YELLOW ALERT: Recorded {init_count} failed systemd unit(s) on startup");
        }

        let mut fallback_interval = tokio::time::interval(Duration::from_secs(30));
        fallback_interval.tick().await; // consume immediate first tick

        loop {
            let triggered = tokio::select! {
                () = cancel.cancelled() => {
                    debug!("Stopping ambient systemd failure watcher");
                    break;
                }
                _ = fallback_interval.tick() => true,
                Some(Ok(_msg)) = async {
                    match sys_stream.as_mut() {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                } => true,
                Some(Ok(_msg)) = async {
                    match user_stream.as_mut() {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                } => true,
            };

            if triggered {
                let count = scan_and_record_failed_units(&registry, &mut known_failed).await;
                if count > 0 {
                    info!("YELLOW ALERT: Recorded {count} newly failed systemd unit(s) into Universal Memory");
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

        // First scan: nginx.service failure should be recorded with Yellow Alert hypothesis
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

        // Verify event and Yellow Alert hypothesis in store
        let events = store.query_events(&TimelineFilter {
            only_errors: true,
            ..Default::default()
        })?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "systemd_unit_failed:nginx.service");
        assert_eq!(
            events[0]
                .details
                .get("alert_level")
                .and_then(|v| v.as_str()),
            Some("yellow")
        );
        let hypothesis = events[0]
            .details
            .get("hypothesis")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert!(hypothesis.contains("Socket bind conflict"));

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

    #[test]
    fn test_multi_unit_failure_isolates_per_unit_logs(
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
                name: "redis.service".to_string(),
                description: "Redis In-Memory Store".to_string(),
                load_state: "loaded".to_string(),
                active_state: "failed".to_string(),
                sub_state: "oom-kill".to_string(),
                unit_path: "/org/freedesktop/systemd1/unit/redis_2eservice".to_string(),
            },
        ];

        let mut log_map = HashMap::new();
        log_map.insert(
            "nginx.service".to_string(),
            vec!["nginx: bind() to 0.0.0.0:80 failed (address already in use)".to_string()],
        );
        log_map.insert(
            "redis.service".to_string(),
            vec!["redis-server: Out of memory: Killed process 9123".to_string()],
        );

        let recorded = process_unit_snapshot_with_log_map(
            &store,
            SystemdScope::System,
            &units,
            &mut known_failed,
            None,
            Some(&log_map),
        );
        assert_eq!(recorded, 2);

        let events = store.query_events(&TimelineFilter {
            only_errors: true,
            ..Default::default()
        })?;
        assert_eq!(events.len(), 2);

        let nginx_ev = events
            .iter()
            .find(|e| e.action == "systemd_unit_failed:nginx.service")
            .ok_or("missing nginx event")?;
        let redis_ev = events
            .iter()
            .find(|e| e.action == "systemd_unit_failed:redis.service")
            .ok_or("missing redis event")?;

        assert!(nginx_ev.details["hypothesis"]
            .as_str()
            .unwrap_or("")
            .contains("Socket bind conflict"));
        assert!(redis_ev.details["hypothesis"]
            .as_str()
            .unwrap_or("")
            .contains("OOM killer"));
        assert!(!redis_ev.details["output"]
            .as_str()
            .unwrap_or("")
            .contains("nginx"));

        Ok(())
    }
}
