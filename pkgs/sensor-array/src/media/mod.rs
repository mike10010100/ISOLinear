//! `PipeWire` audio telemetry and MPRIS media player control.
//!
//! Interfaces with PipeWire/WirePlumber via `wpctl` for hardware sink/source volume,
//! and session D-Bus for `org.mpris.MediaPlayer2` media playback status and controls.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::Connection;

/// Summary of current audio output and media playback state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioStatus {
    /// Volume of default audio output sink (0.0 to 1.0+).
    pub sink_volume: Option<f64>,
    /// Whether the default audio output sink is muted.
    pub sink_muted: Option<bool>,
    /// Active media players detected on the user session bus.
    pub media_players: Vec<MediaPlayerInfo>,
}

/// Metadata and status for an MPRIS-compliant media player.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaPlayerInfo {
    /// D-Bus bus name or identifier for the player (e.g. "spotify", "firefox").
    pub player: String,
    /// Current playback status ("Playing", "Paused", "Stopped", or "Unknown").
    pub playback_status: String,
    /// Track title, if reported.
    pub title: Option<String>,
    /// Track artist, if reported.
    pub artist: Option<String>,
    /// Album name, if reported.
    pub album: Option<String>,
    /// Player volume level (0.0 to 1.0).
    pub volume: Option<f64>,
}

/// Client managing audio volume and media player playback.
#[derive(Debug, Clone)]
pub struct MediaClient {
    session_conn: Option<Connection>,
}

impl MediaClient {
    /// Initializes a new `MediaClient`.
    #[must_use]
    pub const fn new(session_conn: Option<Connection>) -> Self {
        Self { session_conn }
    }

    /// Queries the overall audio and media playback status.
    pub async fn get_status(&self) -> Result<AudioStatus> {
        let (sink_volume, sink_muted) = Self::query_wpctl_volume().await;
        let media_players = self.query_mpris_players().await?;

        // Resilient native D-Bus fallback: if WirePlumber/wpctl is not installed or
        // unavailable, report volume from active session MPRIS players.
        let (sink_volume, sink_muted) = if sink_volume.is_some() {
            (sink_volume, sink_muted)
        } else {
            let player_vol = media_players.iter().find_map(|p| p.volume);
            (player_vol, sink_muted.or(Some(false)))
        };

        Ok(AudioStatus {
            sink_volume,
            sink_muted,
            media_players,
        })
    }

    /// Adjusts the volume of the default audio sink (0.0 to 1.5).
    /// If `WirePlumber` (`wpctl`) is available, sets hardware sink volume.
    /// Otherwise, gracefully falls back to adjusting the active MPRIS player volume via native D-Bus.
    pub async fn set_volume(&self, volume: f64) -> Result<()> {
        let clamped = volume.clamp(0.0, 1.5);

        if let Some(wpctl_bin) = find_wpctl_bin() {
            let vol_str = format!("{clamped:.2}");
            let output = tokio::process::Command::new(wpctl_bin)
                .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &vol_str])
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!("Failed to run wpctl: {e}"))
                })?;

            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr);
                return Err(SensorError::ServiceUnavailable(format!(
                    "wpctl set-volume failed: {err}"
                )));
            }
            return Ok(());
        }

        // Native D-Bus fallback: set active MPRIS player volume
        if self.session_conn.is_some() {
            return self.set_player_volume(None, clamped.min(1.0)).await;
        }

        Err(SensorError::ServiceUnavailable(
            "Neither WirePlumber (wpctl) nor active MPRIS media session is available to adjust volume".to_string(),
        ))
    }

    /// Sets or clears the mute state of the default audio sink.
    /// If `WirePlumber` (`wpctl`) is available, toggles hardware sink mute.
    /// Otherwise, gracefully falls back to pausing the active MPRIS player via native D-Bus.
    pub async fn set_mute(&self, mute: bool) -> Result<()> {
        if let Some(wpctl_bin) = find_wpctl_bin() {
            let mute_arg = if mute { "1" } else { "0" };
            let output = tokio::process::Command::new(wpctl_bin)
                .args(["set-mute", "@DEFAULT_AUDIO_SINK@", mute_arg])
                .output()
                .await
                .map_err(|e| {
                    SensorError::ServiceUnavailable(format!("Failed to run wpctl: {e}"))
                })?;

            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr);
                return Err(SensorError::ServiceUnavailable(format!(
                    "wpctl set-mute failed: {err}"
                )));
            }
            return Ok(());
        }

        // Native D-Bus fallback: pause active media player if muting
        if mute && self.session_conn.is_some() {
            return self.dispatch_mpris(None, "pause").await;
        }

        Err(SensorError::ServiceUnavailable(
            "WirePlumber (wpctl) is not available to toggle hardware mute state".to_string(),
        ))
    }

    /// Sets the volume of an active MPRIS media player directly via D-Bus properties.
    pub async fn set_player_volume(&self, player: Option<&str>, volume: f64) -> Result<()> {
        let conn = self.session_conn.as_ref().ok_or_else(|| {
            SensorError::ServiceUnavailable(
                "Session D-Bus is not available for MPRIS control".to_string(),
            )
        })?;

        let clamped = volume.clamp(0.0, 1.0);
        let target_bus_name = if let Some(p) = player {
            if p.starts_with("org.mpris.MediaPlayer2.") {
                p.to_string()
            } else {
                format!("org.mpris.MediaPlayer2.{p}")
            }
        } else {
            let active = self.list_mpris_names(conn).await?;
            active.into_iter().next().ok_or_else(|| {
                SensorError::ServiceUnavailable("No active MPRIS media players found".to_string())
            })?
        };

        conn.call_method(
            Some(target_bus_name.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &(
                "org.mpris.MediaPlayer2.Player",
                "Volume",
                zbus::zvariant::Value::from(clamped),
            ),
        )
        .await?;

        Ok(())
    }

    /// Dispatches an MPRIS playback action to an active player.
    pub async fn dispatch_mpris(&self, player: Option<&str>, action: &str) -> Result<()> {
        let conn = self.session_conn.as_ref().ok_or_else(|| {
            SensorError::ServiceUnavailable(
                "Session D-Bus is not available for MPRIS control".to_string(),
            )
        })?;

        let mpris_method = match action {
            "play_pause" | "toggle" => "PlayPause",
            "play" => "Play",
            "pause" => "Pause",
            "next" => "Next",
            "previous" | "prev" => "Previous",
            "stop" => "Stop",
            other => {
                return Err(SensorError::InvalidRequest(format!(
                    "Invalid media action '{other}': expected play_pause, play, pause, next, previous, or stop"
                )))
            }
        };

        let target_bus_name = if let Some(p) = player {
            if p.starts_with("org.mpris.MediaPlayer2.") {
                p.to_string()
            } else {
                format!("org.mpris.MediaPlayer2.{p}")
            }
        } else {
            let active = self.list_mpris_names(conn).await?;
            active.into_iter().next().ok_or_else(|| {
                SensorError::ServiceUnavailable("No active MPRIS media players found".to_string())
            })?
        };

        conn.call_method(
            Some(target_bus_name.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.mpris.MediaPlayer2.Player"),
            mpris_method,
            &(),
        )
        .await?;

        Ok(())
    }

    async fn query_wpctl_volume() -> (Option<f64>, Option<bool>) {
        let Some(wpctl_bin) = find_wpctl_bin() else {
            return (None, None);
        };

        let output = tokio::process::Command::new(wpctl_bin)
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .await;

        let Ok(out) = output else {
            return (None, None);
        };

        if !out.status.success() {
            return (None, None);
        }

        let text = String::from_utf8_lossy(&out.stdout);
        parse_wpctl_volume(&text)
    }

    async fn query_mpris_players(&self) -> Result<Vec<MediaPlayerInfo>> {
        let Some(conn) = self.session_conn.as_ref() else {
            return Ok(Vec::new());
        };

        let names = self.list_mpris_names(conn).await?;
        let mut players = Vec::new();

        for name in names {
            let player_label = name
                .strip_prefix("org.mpris.MediaPlayer2.")
                .unwrap_or(&name)
                .to_string();

            let props_reply = conn
                .call_method(
                    Some(name.as_str()),
                    "/org/mpris/MediaPlayer2",
                    Some("org.freedesktop.DBus.Properties"),
                    "GetAll",
                    &("org.mpris.MediaPlayer2.Player"),
                )
                .await;

            let Ok(reply) = props_reply else {
                continue;
            };

            let Ok((props,)): std::result::Result<
                (HashMap<String, zbus::zvariant::OwnedValue>,),
                _,
            > = reply.body().deserialize() else {
                continue;
            };

            let playback_status = props
                .get("PlaybackStatus")
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or("Unknown")
                .to_string();

            let volume = props.get("Volume").and_then(|v| f64::try_from(v).ok());

            let (title, artist, album) = Self::parse_metadata(props.get("Metadata"));

            players.push(MediaPlayerInfo {
                player: player_label,
                playback_status,
                title,
                artist,
                album,
                volume,
            });
        }

        Ok(players)
    }

    async fn list_mpris_names(&self, conn: &Connection) -> Result<Vec<String>> {
        let reply = conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListNames",
                &(),
            )
            .await?;

        let (all_names,): (Vec<String>,) = reply.body().deserialize()?;

        let mpris_names: Vec<String> = all_names
            .into_iter()
            .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
            .collect();

        Ok(mpris_names)
    }

    fn parse_metadata(
        metadata_val: Option<&zbus::zvariant::OwnedValue>,
    ) -> (Option<String>, Option<String>, Option<String>) {
        let Some(val) = metadata_val else {
            return (None, None, None);
        };

        let Ok(dict) = zbus::zvariant::Value::from(val.clone())
            .downcast::<HashMap<String, zbus::zvariant::OwnedValue>>()
        else {
            return (None, None, None);
        };

        let title = dict
            .get("xesam:title")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(ToString::to_string);

        let artist = dict.get("xesam:artist").and_then(|v| {
            zbus::zvariant::Value::from(v.clone())
                .downcast::<Vec<String>>()
                .map_or_else(
                    |_| <&str>::try_from(v).ok().map(ToString::to_string),
                    |artists| Some(artists.join(", ")),
                )
        });

        let album = dict
            .get("xesam:album")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(ToString::to_string);

        (title, artist, album)
    }
}

/// Discovers the path to the `wpctl` `WirePlumber` CLI tool.
#[must_use]
pub fn find_wpctl_bin() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("WPCTL_BIN") {
        let trimmed = path.trim();
        if trimmed == "disabled" || trimmed == "none" || trimmed.is_empty() {
            return None;
        }
        let p = std::path::PathBuf::from(trimmed);
        if p.is_file() {
            return Some(p);
        }
        return None;
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("wpctl");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for fallback in [
        "/run/current-system/sw/bin/wpctl",
        "/usr/bin/wpctl",
        "/usr/local/bin/wpctl",
    ] {
        let p = std::path::PathBuf::from(fallback);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Parses the output of `wpctl get-volume @DEFAULT_AUDIO_SINK@`.
/// Handles outputs such as "Volume: 0.75", "Volume: 0.75 [MUTED]", "Volume: 1.00", or percentages.
#[must_use]
pub fn parse_wpctl_volume(output: &str) -> (Option<f64>, Option<bool>) {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return (None, None);
    }

    let is_muted = trimmed.contains("[MUTED]");
    let cleaned = trimmed.replace("[MUTED]", "");

    let vol_str = cleaned
        .find("Volume:")
        .map_or(cleaned.as_str(), |idx| &cleaned[idx + "Volume:".len()..]);

    let val_token = vol_str.split_whitespace().next().unwrap_or("").trim();
    let volume = val_token.strip_suffix('%').map_or_else(
        || val_token.parse::<f64>().ok().map(|v| v.clamp(0.0, 1.5)),
        |pct| pct.parse::<f64>().ok().map(|v| (v / 100.0).clamp(0.0, 1.5)),
    );

    (volume, Some(is_muted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{OwnedValue, Value};

    #[test]
    fn test_parse_metadata() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut map: HashMap<String, Value<'_>> = HashMap::new();
        map.insert("xesam:title".to_string(), Value::from("Starless"));
        map.insert("xesam:album".to_string(), Value::from("Red"));
        let artists = vec!["King Crimson".to_string()];
        map.insert("xesam:artist".to_string(), Value::from(artists));

        let owned = OwnedValue::try_from(Value::from(map))?;
        let (title, artist, album) = MediaClient::parse_metadata(Some(&owned));
        assert_eq!(title.as_deref(), Some("Starless"));
        assert_eq!(artist.as_deref(), Some("King Crimson"));
        assert_eq!(album.as_deref(), Some("Red"));

        let (none_title, none_artist, none_album) = MediaClient::parse_metadata(None);
        assert!(none_title.is_none());
        assert!(none_artist.is_none());
        assert!(none_album.is_none());

        Ok(())
    }

    #[test]
    fn test_parse_wpctl_volume() {
        // Normal volume
        let (vol, muted) = parse_wpctl_volume("Volume: 0.75");
        assert_eq!(vol, Some(0.75));
        assert_eq!(muted, Some(false));

        // Muted volume
        let (vol, muted) = parse_wpctl_volume("Volume: 0.85 [MUTED]");
        assert_eq!(vol, Some(0.85));
        assert_eq!(muted, Some(true));

        // Volume over 1.0 (PipeWire boost up to 1.5)
        let (vol, muted) = parse_wpctl_volume("Volume: 1.25");
        assert_eq!(vol, Some(1.25));
        assert_eq!(muted, Some(false));

        // Percentage format
        let (vol, muted) = parse_wpctl_volume("Volume: 50% [MUTED]");
        assert_eq!(vol, Some(0.50));
        assert_eq!(muted, Some(true));

        // Empty and corrupted formats
        let (vol, muted) = parse_wpctl_volume("");
        assert_eq!(vol, None);
        assert_eq!(muted, None);

        let (vol, muted) = parse_wpctl_volume("Device busy");
        assert_eq!(vol, None);
        assert_eq!(muted, Some(false));
    }
}
