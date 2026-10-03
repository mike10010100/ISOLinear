//! Systemd D-Bus interface for querying and controlling system and user units.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

/// Execution scope for systemd operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SystemdScope {
    /// System-level manager (`/org/freedesktop/systemd1` on system bus).
    #[default]
    System,
    /// User-level manager (`/org/freedesktop/systemd1` on session bus).
    User,
}

/// Structured representation of a systemd unit summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitSummary {
    /// Primary unit name (e.g. "ssh.service", "hyprland.service").
    pub name: String,
    /// Human-readable unit description.
    pub description: String,
    /// Unit load state (e.g. "loaded", "not-found").
    pub load_state: String,
    /// Unit active state (e.g. "active", "inactive", "failed").
    pub active_state: String,
    /// Unit sub-state (e.g. "running", "dead", "exited").
    pub sub_state: String,
    /// Object path on the message bus.
    pub unit_path: String,
}

/// Detailed status information for a specific systemd unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDetails {
    /// Primary unit name.
    pub name: String,
    /// Human-readable unit description.
    pub description: String,
    /// Load state.
    pub load_state: String,
    /// Active state.
    pub active_state: String,
    /// Sub state.
    pub sub_state: String,
    /// Unit file enablement state (e.g. "enabled", "disabled", "static").
    pub unit_file_state: String,
    /// Scope (system or user).
    pub scope: SystemdScope,
}

/// Client for interacting with `org.freedesktop.systemd1`.
#[derive(Debug, Clone)]
pub struct SystemdClient {
    system_conn: Connection,
    session_conn: Option<Connection>,
}

type UnitTuple = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

impl SystemdClient {
    /// Connects to D-Bus and creates a new `SystemdClient`.
    pub async fn new() -> Result<Self> {
        let system_conn = Connection::system()
            .await
            .map_err(|e| SensorError::Dbus(format!("Failed to connect to system bus: {e}")))?;

        let session_conn = Connection::session().await.ok();

        Ok(Self {
            system_conn,
            session_conn,
        })
    }

    fn get_conn(&self, scope: SystemdScope) -> Result<&Connection> {
        match scope {
            SystemdScope::System => Ok(&self.system_conn),
            SystemdScope::User => self.session_conn.as_ref().ok_or_else(|| {
                SensorError::ServiceUnavailable(
                    "Session bus is not available in this environment".to_string(),
                )
            }),
        }
    }

    /// Lists all units loaded in the specified scope.
    pub async fn list_units(&self, scope: SystemdScope) -> Result<Vec<UnitSummary>> {
        let conn = self.get_conn(scope)?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "ListUnits",
                &(),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("ListUnits failed: {e}")))?;

        let (raw_units,): (Vec<UnitTuple>,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize units: {e}")))?;

        let units = raw_units
            .into_iter()
            .map(
                |(name, description, load_state, active_state, sub_state, _, path, _, _, _)| {
                    UnitSummary {
                        name,
                        description,
                        load_state,
                        active_state,
                        sub_state,
                        unit_path: path.as_str().to_string(),
                    }
                },
            )
            .collect();

        Ok(units)
    }

    /// Fetches detailed properties for a given unit.
    pub async fn get_unit_status(&self, scope: SystemdScope, name: &str) -> Result<UnitDetails> {
        let conn = self.get_conn(scope)?;

        let reply = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "GetUnit",
                &(name),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("GetUnit for '{name}' failed: {e}")))?;

        let (unit_path,): (OwnedObjectPath,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize unit path: {e}")))?;

        let prop_reply = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                unit_path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.systemd1.Unit"),
            )
            .await
            .map_err(|e| {
                SensorError::Dbus(format!("GetAll properties for '{name}' failed: {e}"))
            })?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) = prop_reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize properties: {e}")))?;

        let get_string_prop = |key: &str| -> String {
            props
                .get(key)
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or("unknown")
                .to_string()
        };

        Ok(UnitDetails {
            name: name.to_string(),
            description: get_string_prop("Description"),
            load_state: get_string_prop("LoadState"),
            active_state: get_string_prop("ActiveState"),
            sub_state: get_string_prop("SubState"),
            unit_file_state: get_string_prop("UnitFileState"),
            scope,
        })
    }

    /// Restarts the designated unit.
    pub async fn restart_unit(&self, scope: SystemdScope, name: &str) -> Result<String> {
        let conn = self.get_conn(scope)?;

        let reply = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "RestartUnit",
                &(name, "replace"),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("RestartUnit for '{name}' failed: {e}")))?;

        let (job_path,): (OwnedObjectPath,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize job path: {e}")))?;

        Ok(job_path.as_str().to_string())
    }

    /// Retrieves recent journal logs for a designated unit.
    pub async fn get_unit_logs(
        &self,
        scope: SystemdScope,
        name: &str,
        lines: u32,
    ) -> Result<Vec<String>> {
        if !is_valid_unit_name(name) {
            return Err(SensorError::InvalidRequest(format!(
                "Invalid unit name for journal query: '{name}'"
            )));
        }

        let clamped_lines = lines.clamp(1, 500);

        let mut cmd = tokio::process::Command::new("journalctl");
        cmd.arg("--no-pager");
        cmd.arg("-n").arg(clamped_lines.to_string());

        if scope == SystemdScope::User {
            cmd.arg("--user");
        }
        cmd.arg("-u").arg(name);

        let output = cmd.output().await.map_err(|e| {
            SensorError::ServiceUnavailable(format!("Failed to execute journalctl: {e}"))
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(SensorError::ServiceUnavailable(format!(
                "journalctl failed (exit code {}): {stderr}",
                output.status.code().unwrap_or(-1)
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let log_lines = stdout.lines().map(ToString::to_string).collect();

        Ok(log_lines)
    }
}

fn is_valid_unit_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains(|c: char| {
            c.is_whitespace()
                || c == ';'
                || c == '&'
                || c == '|'
                || c == '$'
                || c == '`'
                || c == '\''
                || c == '"'
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_unit_names() {
        assert!(is_valid_unit_name("sensor-array.service"));
        assert!(is_valid_unit_name("NetworkManager.service"));
        assert!(is_valid_unit_name("user@1000.service"));
        assert!(is_valid_unit_name("hyprland.target"));
    }

    #[test]
    fn test_invalid_unit_names() {
        assert!(!is_valid_unit_name(""));
        assert!(!is_valid_unit_name("-u root"));
        assert!(!is_valid_unit_name("sensor-array.service; reboot"));
        assert!(!is_valid_unit_name("test | sh"));
        assert!(!is_valid_unit_name("service with spaces"));
        assert!(!is_valid_unit_name("$(whoami)"));
    }
}
