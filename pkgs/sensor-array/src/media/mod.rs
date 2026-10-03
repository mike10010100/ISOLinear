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

        Ok(AudioStatus {
            sink_volume,
            sink_muted,
            media_players,
        })
    }

    /// Adjusts the volume of the default audio sink (0.0 to 1.5).
    pub async fn set_volume(&self, volume: f64) -> Result<()> {
        let clamped = volume.clamp(0.0, 1.5);
        let vol_str = format!("{clamped:.2}");

        let output = tokio::process::Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &vol_str])
            .output()
            .await
            .map_err(|e| SensorError::ServiceUnavailable(format!("Failed to run wpctl: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(SensorError::ServiceUnavailable(format!(
                "wpctl set-volume failed: {err}"
            )));
        }

        Ok(())
    }

    /// Sets or clears the mute state of the default audio sink.
    pub async fn set_mute(&self, mute: bool) -> Result<()> {
        let mute_arg = if mute { "1" } else { "0" };

        let output = tokio::process::Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", mute_arg])
            .output()
            .await
            .map_err(|e| SensorError::ServiceUnavailable(format!("Failed to run wpctl: {e}")))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(SensorError::ServiceUnavailable(format!(
                "wpctl set-mute failed: {err}"
            )));
        }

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
        .await
        .map_err(|e| {
            SensorError::Dbus(format!(
                "MPRIS method '{mpris_method}' on '{target_bus_name}' failed: {e}"
            ))
        })?;

        Ok(())
    }

    async fn query_wpctl_volume() -> (Option<f64>, Option<bool>) {
        let output = tokio::process::Command::new("wpctl")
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
        // Format: "Volume: 0.75" or "Volume: 0.75 [MUTED]"
        let is_muted = text.contains("[MUTED]");
        let volume = text
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<f64>().ok());

        (volume, Some(is_muted))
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
            .await
            .map_err(|e| SensorError::Dbus(format!("Failed to list D-Bus names: {e}")))?;

        let (all_names,): (Vec<String>,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize D-Bus names: {e}")))?;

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
}
