//! Desktop notifications (`org.freedesktop.Notifications` over D-Bus)
//! and Wayland clipboard integration (`wl-paste` / `wl-copy`).

use crate::error::{Result, SensorError};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use zbus::{Connection, Variant};

/// Maximum clipboard payload size in bytes (64 KiB) to prevent unbounded memory/context growth.
pub const MAX_CLIPBOARD_BYTES: usize = 65_536;

/// Client for desktop notifications and Wayland clipboard operations.
#[derive(Debug, Clone)]
pub struct DesktopClient {
    session_conn: Option<Connection>,
}

impl DesktopClient {
    /// Creates a new `DesktopClient` backed by the user session D-Bus connection.
    #[must_use]
    pub const fn new(session_conn: Option<Connection>) -> Self {
        Self { session_conn }
    }

    /// Sends a desktop notification via native `org.freedesktop.Notifications.Notify` D-Bus call.
    pub async fn notify(
        &self,
        summary: &str,
        body: &str,
        urgency: &str,
        timeout_ms: i32,
    ) -> Result<u32> {
        let trimmed_summary = summary.trim();
        if trimmed_summary.is_empty() {
            return Err(SensorError::InvalidRequest(
                "Notification 'summary' cannot be empty".to_string(),
            ));
        }

        let urgency_byte: u8 = match urgency.trim().to_ascii_lowercase().as_str() {
            "low" => 0,
            "normal" | "" => 1,
            "critical" => 2,
            other => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid notification urgency '{other}': expected 'low', 'normal', or 'critical'"
                )));
            }
        };

        let conn = self.session_conn.as_ref().ok_or_else(|| {
            SensorError::ServiceUnavailable(
                "User session D-Bus unavailable; cannot send desktop notification".to_string(),
            )
        })?;

        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        hints.insert("urgency", Variant::from(urgency_byte));

        let actions: Vec<&str> = Vec::new();
        let bounded_summary = truncate_str(trimmed_summary, 256);
        let bounded_body = truncate_str(body, 2048);

        let reply = conn
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "ISOLinear Computer",
                    0_u32,
                    "",
                    bounded_summary.as_str(),
                    bounded_body.as_str(),
                    actions,
                    hints,
                    timeout_ms.clamp(-1, 60_000),
                ),
            )
            .await?;

        let (notif_id,): (u32,) = reply.body().deserialize()?;
        Ok(notif_id)
    }

    /// Reads the current Wayland clipboard text using `wl-paste --no-newline` (bounded to 64 KiB).
    pub async fn clipboard_get(&self) -> Result<String> {
        let bin = find_wayland_bin("wl-paste").ok_or_else(|| {
            SensorError::ServiceUnavailable(
                "Wayland clipboard utility 'wl-paste' not found on PATH".to_string(),
            )
        })?;

        let fut = tokio::process::Command::new(bin)
            .args(["--no-newline"])
            .output();

        let out = tokio::time::timeout(Duration::from_secs(5), fut)
            .await
            .map_err(|_| SensorError::Timeout("wl-paste timed out after 5 seconds".to_string()))?
            .map_err(|e| {
                SensorError::ServiceUnavailable(format!("Failed to execute wl-paste: {e}"))
            })?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(SensorError::ServiceUnavailable(format!(
                "wl-paste failed: {}",
                err.trim()
            )));
        }

        let bounded = if out.stdout.len() > MAX_CLIPBOARD_BYTES {
            &out.stdout[..MAX_CLIPBOARD_BYTES]
        } else {
            &out.stdout[..]
        };

        Ok(String::from_utf8_lossy(bounded).to_string())
    }

    /// Writes UTF-8 text into the Wayland clipboard using `wl-copy` (bounded to 64 KiB).
    pub async fn clipboard_set(&self, text: &str) -> Result<usize> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(SensorError::InvalidRequest(format!(
                "Clipboard payload exceeds maximum size of {MAX_CLIPBOARD_BYTES} bytes"
            )));
        }
        if text.contains('\0') {
            return Err(SensorError::InvalidRequest(
                "Clipboard text cannot contain NUL bytes".to_string(),
            ));
        }

        let bin = find_wayland_bin("wl-copy").ok_or_else(|| {
            SensorError::ServiceUnavailable(
                "Wayland clipboard utility 'wl-copy' not found on PATH".to_string(),
            )
        })?;

        let mut child = tokio::process::Command::new(bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                SensorError::ServiceUnavailable(format!("Failed to spawn wl-copy: {e}"))
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes()).await?;
            stdin.shutdown().await?;
        }

        let out = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
            .await
            .map_err(|_| SensorError::Timeout("wl-copy timed out after 5 seconds".to_string()))?
            .map_err(|e| SensorError::ServiceUnavailable(format!("wl-copy wait failed: {e}")))?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(SensorError::ServiceUnavailable(format!(
                "wl-copy failed: {}",
                err.trim()
            )));
        }

        Ok(text.len())
    }
}

fn truncate_str(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn find_wayland_bin(name: &str) -> Option<PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for prefix in ["/run/current-system/sw/bin", "/usr/bin"] {
        let p = PathBuf::from(prefix).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_notify_validation_and_offline_handling() {
        let client = DesktopClient::new(None);
        assert!(matches!(
            client.notify("", "body", "normal", 3000).await,
            Err(SensorError::InvalidRequest(_))
        ));
        assert!(matches!(
            client.notify("Title", "body", "urgent_bad", 3000).await,
            Err(SensorError::InvalidRequest(_))
        ));
        assert!(matches!(
            client.notify("Title", "body", "normal", 3000).await,
            Err(SensorError::ServiceUnavailable(_))
        ));
    }

    #[tokio::test]
    async fn test_clipboard_set_rejects_oversized_and_nul() {
        let client = DesktopClient::new(None);
        let huge = "a".repeat(MAX_CLIPBOARD_BYTES + 1);
        assert!(matches!(
            client.clipboard_set(&huge).await,
            Err(SensorError::InvalidRequest(_))
        ));
        assert!(matches!(
            client.clipboard_set("abc\0def").await,
            Err(SensorError::InvalidRequest(_))
        ));
    }
}
