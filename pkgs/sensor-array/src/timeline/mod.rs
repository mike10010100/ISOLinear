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

pub mod semantic;

/// Default maximum number of rows retained in Universal Memory (`timeline.db`) before pruning oldest rows.
pub const MAX_TIMELINE_ROWS: usize = 10_000;

/// Query filter options for retrieving timeline events.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimelineFilter {
    /// Retrieve only events occurring within the last N seconds.
    pub since_seconds_ago: Option<u64>,
    /// Filter by exact event type.
    pub event_type: Option<String>,
    /// Filter by any of the specified event types (`event_type IN (...)`).
    #[serde(default)]
    pub event_types: Option<Vec<String>>,
    /// Filter by specific action or tool name.
    pub action: Option<String>,
    /// Filter by status (`success`, `error`, etc.).
    pub status: Option<String>,
    /// If true, restrict results exclusively to failure events.
    pub only_errors: bool,
    /// Search query matched against action, tags, or details text with FTS5 or semantic intent recall.
    pub search: Option<String>,
    /// Whether to enable semantic intent expansion and relevance ranking (default: true).
    pub semantic: Option<bool>,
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

        // 1. Try durable /persist or /var/lib/isolinear path if available and writable
        for candidate in ["/persist/var/lib/isolinear", "/var/lib/isolinear"] {
            let persist_dir = Path::new(candidate);
            if persist_dir.is_dir() || std::fs::create_dir_all(persist_dir).is_ok() {
                let db_path = persist_dir.join("timeline.db");
                if Connection::open(&db_path).is_ok() {
                    return db_path;
                }
            }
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
             CREATE INDEX IF NOT EXISTS idx_timeline_event_type ON timeline_events(event_type);

             CREATE VIRTUAL TABLE IF NOT EXISTS timeline_events_fts USING fts5(
                 action,
                 tags,
                 details,
                 content='timeline_events',
                 content_rowid='id',
                 tokenize='porter unicode61'
             );

             CREATE TRIGGER IF NOT EXISTS timeline_events_ai AFTER INSERT ON timeline_events BEGIN
                 INSERT INTO timeline_events_fts(rowid, action, tags, details)
                 VALUES (new.id, new.action, new.tags, new.details);
             END;

             CREATE TRIGGER IF NOT EXISTS timeline_events_ad AFTER DELETE ON timeline_events BEGIN
                 INSERT INTO timeline_events_fts(timeline_events_fts, rowid, action, tags, details)
                 VALUES ('delete', old.id, old.action, old.tags, old.details);
             END;

             CREATE TRIGGER IF NOT EXISTS timeline_events_au AFTER UPDATE ON timeline_events BEGIN
                 INSERT INTO timeline_events_fts(timeline_events_fts, rowid, action, tags, details)
                 VALUES ('delete', old.id, old.action, old.tags, old.details);
                 INSERT INTO timeline_events_fts(rowid, action, tags, details)
                 VALUES (new.id, new.action, new.tags, new.details);
             END;",
        )?;

        // Rebuild FTS index if external table has events but FTS index is empty
        let needs_rebuild: bool = conn
            .query_row(
                "SELECT (SELECT count(*) FROM timeline_events) > 0 AND (SELECT count(*) FROM timeline_events_fts) == 0",
                [],
                |row| row.get(0),
            )
            .unwrap_or(false);

        if needs_rebuild {
            conn.execute_batch(
                "INSERT INTO timeline_events_fts(timeline_events_fts) VALUES('rebuild');",
            )?;
        }

        Ok(())
    }

    /// Records an event into the timeline and returns the newly generated record ID.
    ///
    /// Automatically enforces the `MAX_TIMELINE_ROWS` retention ceiling so `timeline.db`
    /// cannot grow unbounded over long-lived workstation sessions.
    pub fn record_event(&self, entry: &TimelineEntry) -> Result<i64> {
        let details_str = serde_json::to_string(&entry.details)?;
        let tags_str = entry.tags.join(",");

        let conn = self.conn.lock().map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to acquire database lock: {e}"))
        })?;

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

        let row_id = conn.last_insert_rowid();
        let _ = Self::prune_excess_rows_inner(&conn, MAX_TIMELINE_ROWS);
        drop(conn);
        Ok(row_id)
    }

    /// Prunes the oldest events whenever total stored rows exceed `max_rows`.
    /// Returns the number of deleted rows.
    pub fn prune_excess_rows(&self, max_rows: usize) -> Result<usize> {
        let conn = self.conn.lock().map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to acquire database lock: {e}"))
        })?;
        Self::prune_excess_rows_inner(&conn, max_rows)
    }

    fn prune_excess_rows_inner(conn: &Connection, max_rows: usize) -> Result<usize> {
        let keep = i64::try_from(max_rows.max(1)).unwrap_or(i64::MAX);
        let count: i64 =
            conn.query_row("SELECT count(*) FROM timeline_events", [], |r| r.get(0))?;
        if count <= keep {
            return Ok(0);
        }
        let deleted = conn.execute(
            "DELETE FROM timeline_events
             WHERE id NOT IN (
                 SELECT id FROM timeline_events
                 ORDER BY timestamp DESC, id DESC
                 LIMIT ?1
             )",
            [keep],
        )?;
        Ok(deleted)
    }

    fn append_common_filters(
        sql: &mut String,
        params: &mut Vec<Box<dyn ToSql>>,
        filter: &TimelineFilter,
    ) {
        if let Some(since_secs) = filter.since_seconds_ago {
            let current = now_epoch_secs();
            let min_ts = i64::try_from(current.saturating_sub(since_secs)).unwrap_or(0);
            sql.push_str(" AND e.timestamp >= ?");
            params.push(Box::new(min_ts));
        }

        if filter.only_errors {
            sql.push_str(" AND e.status = 'error'");
        } else if let Some(ref st) = filter.status {
            sql.push_str(" AND e.status = ?");
            params.push(Box::new(st.clone()));
        }

        if let Some(ref et) = filter.event_type {
            sql.push_str(" AND e.event_type = ?");
            params.push(Box::new(et.clone()));
        }

        if let Some(ref ets) = filter.event_types {
            let clean: Vec<&String> = ets.iter().filter(|s| !s.trim().is_empty()).collect();
            if !clean.is_empty() {
                let placeholders = vec!["?"; clean.len()].join(", ");
                sql.push_str(" AND e.event_type IN (");
                sql.push_str(&placeholders);
                sql.push(')');
                for et in clean {
                    params.push(Box::new(et.clone()));
                }
            }
        }

        if let Some(ref act) = filter.action {
            sql.push_str(" AND e.action = ?");
            params.push(Box::new(act.clone()));
        }
    }

    fn query_events_fts(
        conn: &Connection,
        filter: &TimelineFilter,
        fts_query: &str,
    ) -> Result<Vec<TimelineEntry>> {
        let mut sql = String::from(
            "SELECT e.id, e.timestamp, e.iso_timestamp, e.event_type, e.source, e.action, e.status, e.duration_ms, e.details, e.tags
             FROM timeline_events_fts
             JOIN timeline_events e ON e.id = timeline_events_fts.rowid
             WHERE timeline_events_fts MATCH ?",
        );
        let mut params: Vec<Box<dyn ToSql>> = vec![Box::new(fts_query.to_string())];
        Self::append_common_filters(&mut sql, &mut params, filter);

        sql.push_str(
            " ORDER BY bm25(timeline_events_fts, 5.0, 2.0, 1.0) ASC, e.timestamp DESC, e.id DESC LIMIT ?",
        );
        let limit = i64::from(filter.limit.unwrap_or(20).clamp(1, 100));
        params.push(Box::new(limit));

        let param_refs: Vec<&dyn ToSql> = params.iter().map(|b| &**b).collect();
        let mut stmt = conn.prepare(&sql)?;
        parse_timeline_rows(&mut stmt, &param_refs)
    }

    fn query_events_like(
        conn: &Connection,
        filter: &TimelineFilter,
        search_term: &str,
    ) -> Result<Vec<TimelineEntry>> {
        let mut sql = String::from(
            "SELECT e.id, e.timestamp, e.iso_timestamp, e.event_type, e.source, e.action, e.status, e.duration_ms, e.details, e.tags
             FROM timeline_events e
             WHERE (e.details LIKE ? OR e.tags LIKE ? OR e.action LIKE ?)",
        );
        let pattern = format!("%{search_term}%");
        let mut params: Vec<Box<dyn ToSql>> = vec![
            Box::new(pattern.clone()),
            Box::new(pattern.clone()),
            Box::new(pattern),
        ];
        Self::append_common_filters(&mut sql, &mut params, filter);

        sql.push_str(" ORDER BY e.timestamp DESC, e.id DESC LIMIT ?");
        let limit = i64::from(filter.limit.unwrap_or(20).clamp(1, 100));
        params.push(Box::new(limit));

        let param_refs: Vec<&dyn ToSql> = params.iter().map(|b| &**b).collect();
        let mut stmt = conn.prepare(&sql)?;
        parse_timeline_rows(&mut stmt, &param_refs)
    }

    fn query_events_all(conn: &Connection, filter: &TimelineFilter) -> Result<Vec<TimelineEntry>> {
        let mut sql = String::from(
            "SELECT e.id, e.timestamp, e.iso_timestamp, e.event_type, e.source, e.action, e.status, e.duration_ms, e.details, e.tags
             FROM timeline_events e
             WHERE 1=1",
        );
        let mut params: Vec<Box<dyn ToSql>> = Vec::new();
        Self::append_common_filters(&mut sql, &mut params, filter);

        sql.push_str(" ORDER BY e.timestamp DESC, e.id DESC LIMIT ?");
        let limit = i64::from(filter.limit.unwrap_or(20).clamp(1, 100));
        params.push(Box::new(limit));

        let param_refs: Vec<&dyn ToSql> = params.iter().map(|b| &**b).collect();
        let mut stmt = conn.prepare(&sql)?;
        parse_timeline_rows(&mut stmt, &param_refs)
    }

    /// Queries events matching the specified filter criteria ordered newest first.
    #[allow(clippy::significant_drop_tightening)]
    pub fn query_events(&self, filter: &TimelineFilter) -> Result<Vec<TimelineEntry>> {
        let conn = self.conn.lock().map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to acquire database lock: {e}"))
        })?;

        if let Some(search_raw) = filter
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let semantic = filter.semantic.unwrap_or(true);
            if let Some(fts_expr) = semantic::build_fts_query(search_raw, semantic) {
                match Self::query_events_fts(&conn, filter, &fts_expr) {
                    Ok(results) if !results.is_empty() => return Ok(results),
                    Ok(_) => {
                        tracing::debug!(
                            "FTS5 query yielded 0 results; falling back to substring LIKE search"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            "FTS5 query failed ({e}); falling back to substring LIKE search"
                        );
                    }
                }
            }

            Self::query_events_like(&conn, filter, search_raw)
        } else {
            Self::query_events_all(&conn, filter)
        }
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

fn parse_timeline_rows(
    stmt: &mut rusqlite::Statement<'_>,
    params: &[&dyn ToSql],
) -> Result<Vec<TimelineEntry>> {
    let rows = stmt.query_map(params_from_iter(params.iter().copied()), |row| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_fts5_support() -> Result<()> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE timeline_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 action TEXT NOT NULL,
                 tags TEXT NOT NULL,
                 details TEXT NOT NULL
             );

             CREATE VIRTUAL TABLE timeline_events_fts USING fts5(
                 action,
                 tags,
                 details,
                 content='timeline_events',
                 content_rowid='id',
                 tokenize='porter unicode61'
             );

             CREATE TRIGGER timeline_events_ai AFTER INSERT ON timeline_events BEGIN
                 INSERT INTO timeline_events_fts(rowid, action, tags, details)
                 VALUES (new.id, new.action, new.tags, new.details);
             END;

             INSERT INTO timeline_events (action, tags, details)
             VALUES ('compile_code', 'cargo,build', 'compilation failed with exit code 101');

             INSERT INTO timeline_events (action, tags, details)
             VALUES ('network_connect', 'wifi,wlan0', 'interface wlan0 deauthenticated');",
        )?;

        // Test Porter stemming: 'failing' matches 'failed'
        let mut stmt = conn.prepare(
            "SELECT rowid FROM timeline_events_fts WHERE timeline_events_fts MATCH 'failing'",
        )?;
        let mut rows = stmt.query([])?;
        let first_id: i64 = rows
            .next()?
            .ok_or_else(|| SensorError::InvalidRequest("Missing expected row".to_string()))?
            .get(0)?;
        assert_eq!(first_id, 1);

        // Test phrase / OR query
        let query = "\"build failure\" OR (\"build\" AND \"failure\") OR \"exit code 101\"";
        let mut stmt = conn.prepare(
            "SELECT rowid, bm25(timeline_events_fts, 5.0, 2.0, 1.0) AS rank
             FROM timeline_events_fts
             WHERE timeline_events_fts MATCH ?
             ORDER BY rank ASC",
        )?;
        let mut rows = stmt.query([query])?;
        let second_id: i64 = rows
            .next()?
            .ok_or_else(|| SensorError::InvalidRequest("Missing expected row".to_string()))?
            .get(0)?;
        assert_eq!(second_id, 1); // Row 1 matches exit code 101!
        drop(rows);

        // Test JOIN with timeline_events and BM25 ranking
        let join_sql = "SELECT e.id, e.action, e.tags, e.details
             FROM timeline_events_fts
             JOIN timeline_events e ON e.id = timeline_events_fts.rowid
             WHERE timeline_events_fts MATCH ?
             ORDER BY bm25(timeline_events_fts, 5.0, 2.0, 1.0) ASC, e.id DESC
             LIMIT 10";
        let mut stmt = conn.prepare(join_sql)?;
        let mut rows = stmt.query(["\"exit code 101\""])?;
        let matched_id: i64 = rows
            .next()?
            .ok_or_else(|| SensorError::InvalidRequest("Missing expected row".to_string()))?
            .get(0)?;
        assert_eq!(matched_id, 1);
        drop(rows);

        Ok(())
    }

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
