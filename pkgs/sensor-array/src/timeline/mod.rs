//! `ISOLinear` Universal Memory & Audit Trail (Layer 5).
//!
//! Provides durable, structured, local SQLite event logging for system interactions,
//! tool executions, Holodeck sandboxing sessions, and error occurrences.

use crate::error::{Result, SensorError};
use rusqlite::{params_from_iter, Connection, ToSql};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the current Unix epoch time in seconds.
#[must_use]
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Formats a Unix epoch timestamp as an ISO 8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
pub fn format_iso_timestamp(epoch_secs: u64) -> String {
    let secs_in_day = 86_400_u64;
    let days = epoch_secs / secs_in_day;
    let day_secs = epoch_secs % secs_in_day;

    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;

    // Civil day algorithm (Howard Hinnant formula)
    let z = (days as i64) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let final_y = if m <= 2 { y + 1 } else { y };

    format!("{final_y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// A single structured event in the Universal Memory timeline.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TimelineEntry {
    /// Unique database record identifier.
    pub id: Option<i64>,
    /// Unix epoch timestamp in seconds.
    pub timestamp: u64,
    /// Human-readable ISO 8601 UTC timestamp.
    pub iso_timestamp: String,
    /// Category of the event (e.g. `tool_execution`, `user_prompt`, `service_event`).
    pub event_type: String,
    /// Originating subsystem (e.g. `sensor-array`, `agent-bridge`, `holodeck`).
    pub source: String,
    /// Action or tool name executed (e.g. `network_get_status`, `holodeck_exec`).
    pub action: String,
    /// Outcome status (`success`, `error`, `info`, or `warning`).
    pub status: String,
    /// Execution latency in milliseconds, if applicable.
    pub duration_ms: Option<u64>,
    /// Structured payload containing arguments, outputs, or error details.
    pub details: Value,
    /// Categorical tags for indexing and search.
    pub tags: Vec<String>,
}

/// Query filter options for retrieving timeline events.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimelineFilter {
    /// Retrieve only events occurring within the last N seconds.
    pub since_seconds_ago: Option<u64>,
    /// Filter by exact event type.
    pub event_type: Option<String>,
    /// Filter by specific action or tool name.
    pub action: Option<String>,
    /// Filter by status (`success`, `error`, etc.).
    pub status: Option<String>,
    /// If true, restrict results exclusively to failure events.
    pub only_errors: bool,
    /// Search substring matched against action, tags, or details text.
    pub search: Option<String>,
    /// Maximum number of records to return (defaults to 20, capped at 100).
    pub limit: Option<u32>,
}

/// Thread-safe SQLite event store for Universal Memory.
#[derive(Debug)]
pub struct TimelineStore {
    conn: Mutex<Connection>,
    db_path: PathBuf,
}

impl TimelineStore {
    /// Resolves the canonical timeline database file path.
    #[must_use]
    pub fn default_db_path() -> PathBuf {
        if let Ok(path) = std::env::var("ISOLINEAR_TIMELINE_DB") {
            return PathBuf::from(path);
        }

        // 1. Try durable /persist path if available and writable
        let persist_dir = Path::new("/persist/var/lib/isolinear");
        if persist_dir.is_dir() || std::fs::create_dir_all(persist_dir).is_ok() {
            return persist_dir.join("timeline.db");
        }

        // 2. Try user XDG data directory (persisted across boots via impermanence)
        if let Ok(home) = std::env::var("HOME") {
            let xdg_data = PathBuf::from(home).join(".local/share/isolinear");
            if std::fs::create_dir_all(&xdg_data).is_ok() {
                return xdg_data.join("timeline.db");
            }
        }

        // 3. Fallback to /tmp
        let tmp_dir = Path::new("/tmp/isolinear");
        let _ = std::fs::create_dir_all(tmp_dir);
        tmp_dir.join("timeline.db")
    }

    /// Resolves user XDG state/data directory path.
    #[must_use]
    pub fn xdg_fallback_path() -> PathBuf {
        if let Ok(home) = std::env::var("HOME") {
            let xdg_data = PathBuf::from(home).join(".local/share/isolinear");
            let _ = std::fs::create_dir_all(&xdg_data);
            return xdg_data.join("timeline.db");
        }
        let tmp_dir = Path::new("/tmp/isolinear");
        let _ = std::fs::create_dir_all(tmp_dir);
        tmp_dir.join("timeline.db")
    }

    /// Opens or initializes the default Universal Memory SQLite database with resilient fallbacks.
    pub fn open_default() -> Result<Self> {
        let primary_path = Self::default_db_path();
        match Self::open_at(&primary_path) {
            Ok(store) => Ok(store),
            Err(e) => {
                tracing::warn!(
                    "Failed to open primary timeline DB at '{}': {e}. Falling back to user XDG path",
                    primary_path.display()
                );
                let fallback = Self::xdg_fallback_path();
                match Self::open_at(&fallback) {
                    Ok(store) => Ok(store),
                    Err(fallback_err) => {
                        tracing::warn!(
                            "Failed to open XDG timeline DB at '{}': {fallback_err}. Falling back to /tmp",
                            fallback.display()
                        );
                        let tmp_path = Path::new("/tmp/isolinear/timeline.db");
                        Self::open_at(tmp_path)
                    }
                }
            }
        }
    }

    /// Opens or initializes a timeline database at the specified path.
    pub fn open_at(path: impl AsRef<Path>) -> Result<Self> {
        let p = path.as_ref().to_path_buf();
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let conn = Connection::open(&p)?;
        Self::init_db(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            db_path: p,
        })
    }

    /// Opens an in-memory database for hermetic unit testing.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_db(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            db_path: PathBuf::from(":memory:"),
        })
    }

    /// Returns the filesystem path to the active database.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    fn init_db(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;

             CREATE TABLE IF NOT EXISTS timeline_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 timestamp INTEGER NOT NULL,
                 iso_timestamp TEXT NOT NULL,
                 event_type TEXT NOT NULL,
                 source TEXT NOT NULL,
                 action TEXT NOT NULL,
                 status TEXT NOT NULL,
                 duration_ms INTEGER,
                 details TEXT NOT NULL,
                 tags TEXT NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_timeline_timestamp ON timeline_events(timestamp DESC);
             CREATE INDEX IF NOT EXISTS idx_timeline_status ON timeline_events(status);
             CREATE INDEX IF NOT EXISTS idx_timeline_action ON timeline_events(action);
             CREATE INDEX IF NOT EXISTS idx_timeline_event_type ON timeline_events(event_type);",
        )?;
        Ok(())
    }

    /// Records an event into the timeline and returns the newly generated record ID.
    pub fn record_event(&self, entry: &TimelineEntry) -> Result<i64> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| SensorError::ServiceUnavailable(format!("Failed to acquire database lock: {e}")))?;

        let details_str = serde_json::to_string(&entry.details)?;
        let tags_str = entry.tags.join(",");

        conn.execute(
            "INSERT INTO timeline_events (
                timestamp, iso_timestamp, event_type, source, action, status, duration_ms, details, tags
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            (
                i64::try_from(entry.timestamp).unwrap_or(i64::MAX),
                &entry.iso_timestamp,
                &entry.event_type,
                &entry.source,
                &entry.action,
                &entry.status,
                entry
                    .duration_ms
                    .map(|d| i64::try_from(d).unwrap_or(i64::MAX)),
                &details_str,
                &tags_str,
            ),
        )?;

        Ok(conn.last_insert_rowid())
    }

    /// Queries events matching the specified filter criteria ordered newest first.
    #[allow(clippy::significant_drop_tightening)]
    pub fn query_events(&self, filter: &TimelineFilter) -> Result<Vec<TimelineEntry>> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| SensorError::ServiceUnavailable(format!("Failed to acquire database lock: {e}")))?;

        let mut sql = String::from(
            "SELECT id, timestamp, iso_timestamp, event_type, source, action, status, duration_ms, details, tags
             FROM timeline_events WHERE 1=1",
        );
        let mut params: Vec<Box<dyn ToSql>> = Vec::new();

        if let Some(since_secs) = filter.since_seconds_ago {
            let current = now_epoch_secs();
            let min_ts = i64::try_from(current.saturating_sub(since_secs)).unwrap_or(0);
            sql.push_str(" AND timestamp >= ?");
            params.push(Box::new(min_ts));
        }

        if filter.only_errors {
            sql.push_str(" AND status = 'error'");
        } else if let Some(ref st) = filter.status {
            sql.push_str(" AND status = ?");
            params.push(Box::new(st.clone()));
        }

        if let Some(ref et) = filter.event_type {
            sql.push_str(" AND event_type = ?");
            params.push(Box::new(et.clone()));
        }

        if let Some(ref act) = filter.action {
            sql.push_str(" AND action = ?");
            params.push(Box::new(act.clone()));
        }

        if let Some(ref search) = filter.search {
            sql.push_str(" AND (details LIKE ? OR tags LIKE ? OR action LIKE ?)");
            let pattern = format!("%{search}%");
            params.push(Box::new(pattern.clone()));
            params.push(Box::new(pattern.clone()));
            params.push(Box::new(pattern));
        }

        sql.push_str(" ORDER BY timestamp DESC, id DESC LIMIT ?");
        let limit = i64::from(filter.limit.unwrap_or(20).clamp(1, 100));
        params.push(Box::new(limit));

        let param_refs: Vec<&dyn ToSql> = params.iter().map(|b| &**b).collect();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(param_refs), |row| {
            let id: i64 = row.get(0)?;
            let ts: i64 = row.get(1)?;
            let iso_ts: String = row.get(2)?;
            let event_type: String = row.get(3)?;
            let source: String = row.get(4)?;
            let action: String = row.get(5)?;
            let status: String = row.get(6)?;
            let dur: Option<i64> = row.get(7)?;
            let details_raw: String = row.get(8)?;
            let tags_raw: String = row.get(9)?;

            let details = serde_json::from_str(&details_raw).unwrap_or(Value::String(details_raw));
            let tags = tags_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();

            Ok(TimelineEntry {
                id: Some(id),
                timestamp: u64::try_from(ts.max(0)).unwrap_or(0),
                iso_timestamp: iso_ts,
                event_type,
                source,
                action,
                status,
                duration_ms: dur.map(|d| u64::try_from(d.max(0)).unwrap_or(0)),
                details,
                tags,
            })
        })?;

        let mut results = Vec::new();
        for r in rows {
            results.push(r?);
        }
        Ok(results)
    }

    /// Queries the most recent system or tool failures.
    pub fn query_recent_failures(&self, limit: u32) -> Result<Vec<TimelineEntry>> {
        self.query_events(&TimelineFilter {
            only_errors: true,
            limit: Some(limit),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_iso_timestamp_formatting() {
        assert_eq!(format_iso_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn test_record_and_query_events() -> Result<()> {
        let store = TimelineStore::open_in_memory()?;

        let entry1 = TimelineEntry {
            id: None,
            timestamp: 1_700_000_000,
            iso_timestamp: format_iso_timestamp(1_700_000_000),
            event_type: "tool_execution".to_string(),
            source: "sensor-array".to_string(),
            action: "network_get_status".to_string(),
            status: "success".to_string(),
            duration_ms: Some(15),
            details: json!({"ip": "192.168.86.51"}),
            tags: vec!["network".to_string(), "telemetry".to_string()],
        };

        let entry2 = TimelineEntry {
            id: None,
            timestamp: 1_700_000_100,
            iso_timestamp: format_iso_timestamp(1_700_000_100),
            event_type: "tool_execution".to_string(),
            source: "sensor-array".to_string(),
            action: "holodeck_exec".to_string(),
            status: "error".to_string(),
            duration_ms: Some(250),
            details: json!({"error": "compiler error in build.rs"}),
            tags: vec!["holodeck".to_string(), "sandbox".to_string()],
        };

        let id1 = store.record_event(&entry1)?;
        let id2 = store.record_event(&entry2)?;
        assert_eq!(id1, 1);
        assert_eq!(id2, 2);

        // Query all
        let all = store.query_events(&TimelineFilter::default())?;
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].action, "holodeck_exec"); // Newest first

        // Query only errors
        let errors = store.query_recent_failures(10)?;
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].action, "holodeck_exec");
        assert_eq!(errors[0].status, "error");

        // Search query
        let search_res = store.query_events(&TimelineFilter {
            search: Some("compiler error".to_string()),
            ..Default::default()
        })?;
        assert_eq!(search_res.len(), 1);
        assert_eq!(search_res[0].id, Some(2));

        Ok(())
    }

    #[test]
    fn test_xdg_fallback_path() {
        let path = TimelineStore::xdg_fallback_path();
        assert!(path.ends_with("timeline.db"));
    }

    #[test]
    fn test_open_default_resilience() {
        let store = TimelineStore::open_default();
        assert!(store.is_ok());
    }
}
