//! Native `BlueZ` (`org.bluez`) D-Bus client for Bluetooth telemetry and device control.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

/// Information about a local Bluetooth host controller adapter.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BluetoothAdapter {
    /// D-Bus object path (e.g. `"/org/bluez/hci0"`).
    pub path: String,
    /// Adapter MAC address.
    pub address: String,
    /// Hardware adapter name.
    pub name: String,
    /// User-friendly adapter alias.
    pub alias: String,
    /// Whether the adapter radio is currently powered on.
    pub powered: bool,
    /// Whether device discovery/scanning is active.
    pub discovering: bool,
}

/// Information about a known or discovered Bluetooth peripheral device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BluetoothDevice {
    /// D-Bus object path (e.g. `"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"`).
    pub path: String,
    /// Peripheral MAC address.
    pub address: String,
    /// Advertised device name, if known.
    pub name: Option<String>,
    /// Friendly alias.
    pub alias: String,
    /// Whether the device is paired.
    pub paired: bool,
    /// Whether the device is trusted.
    pub trusted: bool,
    /// Whether the device is currently connected.
    pub connected: bool,
    /// Optional freedesktop icon hint (e.g. `"audio-headphones"`, `"input-keyboard"`).
    pub icon: Option<String>,
    /// Signal strength (RSSI in dBm), if reported.
    pub rssi: Option<i16>,
}

/// Aggregated Bluetooth status across adapters and devices.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BluetoothStatus {
    /// Whether the `org.bluez` D-Bus service is reachable.
    pub available: bool,
    /// Local Bluetooth adapters.
    pub adapters: Vec<BluetoothAdapter>,
    /// Known or discovered Bluetooth devices.
    pub devices: Vec<BluetoothDevice>,
}

/// Native D-Bus client for `org.bluez`.
#[derive(Debug, Clone)]
pub struct BluetoothClient {
    system_conn: Connection,
}

impl BluetoothClient {
    /// Connects to the system D-Bus and constructs a `BluetoothClient`.
    pub async fn new() -> Result<Self> {
        let system_conn = Connection::system().await?;
        Ok(Self { system_conn })
    }

    /// Queries `org.bluez` for all Bluetooth adapters and known/connected devices.
    pub async fn get_status(&self) -> Result<BluetoothStatus> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.bluez"),
                "/",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            )
            .await;

        let Ok(msg) = reply else {
            return Ok(BluetoothStatus {
                available: false,
                adapters: Vec::new(),
                devices: Vec::new(),
            });
        };

        let objects: ManagedObjects = msg.body().deserialize().unwrap_or_default();
        let mut adapters = Vec::new();
        let mut devices = Vec::new();

        for (obj_path, interfaces) in objects {
            if let Some(props) = interfaces.get("org.bluez.Adapter1") {
                adapters.push(BluetoothAdapter {
                    path: obj_path.as_str().to_string(),
                    address: prop_string(props, "Address").unwrap_or_default(),
                    name: prop_string(props, "Name").unwrap_or_default(),
                    alias: prop_string(props, "Alias").unwrap_or_default(),
                    powered: prop_bool(props, "Powered").unwrap_or(false),
                    discovering: prop_bool(props, "Discovering").unwrap_or(false),
                });
            }
            if let Some(props) = interfaces.get("org.bluez.Device1") {
                let address = prop_string(props, "Address").unwrap_or_default();
                let name = prop_string(props, "Name");
                let alias = prop_string(props, "Alias")
                    .or_else(|| name.clone())
                    .unwrap_or_else(|| address.clone());
                devices.push(BluetoothDevice {
                    path: obj_path.as_str().to_string(),
                    address,
                    name,
                    alias,
                    paired: prop_bool(props, "Paired").unwrap_or(false),
                    trusted: prop_bool(props, "Trusted").unwrap_or(false),
                    connected: prop_bool(props, "Connected").unwrap_or(false),
                    icon: prop_string(props, "Icon"),
                    rssi: props.get("RSSI").and_then(|v| i16::try_from(v).ok()),
                });
            }
        }

        adapters.sort_by(|a, b| a.path.cmp(&b.path));
        devices.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| a.alias.cmp(&b.alias))
        });

        Ok(BluetoothStatus {
            available: true,
            adapters,
            devices,
        })
    }

    /// Dispatches a Bluetooth control action (`power_on`, `power_off`, `scan`, `connect`, `disconnect`).
    pub async fn control(&self, action: &str, device_query: Option<&str>) -> Result<Value> {
        let status = self.get_status().await?;
        if !status.available {
            return Err(SensorError::ServiceUnavailable(
                "BlueZ Bluetooth daemon (org.bluez) is not running or unavailable".to_string(),
            ));
        }

        match action {
            "power_on" | "power_off" => {
                let adapter = status.adapters.first().ok_or_else(|| {
                    SensorError::ServiceUnavailable("No Bluetooth adapter hardware detected".to_string())
                })?;
                let powered = action == "power_on";
                self.system_conn
                    .call_method(
                        Some("org.bluez"),
                        adapter.path.as_str(),
                        Some("org.freedesktop.DBus.Properties"),
                        "Set",
                        &("org.bluez.Adapter1", "Powered", Variant::from(powered)),
                    )
                    .await?;
                Ok(json!({
                    "action": action,
                    "adapter": adapter.path,
                    "powered": powered,
                }))
            }
            "scan" => {
                let adapter = status.adapters.first().ok_or_else(|| {
                    SensorError::ServiceUnavailable("No Bluetooth adapter hardware detected".to_string())
                })?;
                let _ = self
                    .system_conn
                    .call_method(
                        Some("org.bluez"),
                        adapter.path.as_str(),
                        Some("org.bluez.Adapter1"),
                        "StartDiscovery",
                        &(),
                    )
                    .await;
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let _ = self
                    .system_conn
                    .call_method(
                        Some("org.bluez"),
                        adapter.path.as_str(),
                        Some("org.bluez.Adapter1"),
                        "StopDiscovery",
                        &(),
                    )
                    .await;
                let updated = self.get_status().await?;
                Ok(serde_json::to_value(&updated)?)
            }
            "connect" | "disconnect" => {
                let query = device_query
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        SensorError::InvalidRequest(format!(
                            "Action '{action}' requires a 'device' name, alias, or MAC address"
                        ))
                    })?;

                let matched = find_matching_device(&status.devices, query).ok_or_else(|| {
                    SensorError::InvalidRequest(format!(
                        "No known Bluetooth device matching '{query}' found"
                    ))
                })?;

                let method = if action == "connect" {
                    "Connect"
                } else {
                    "Disconnect"
                };
                self.system_conn
                    .call_method(
                        Some("org.bluez"),
                        matched.path.as_str(),
                        Some("org.bluez.Device1"),
                        method,
                        &(),
                    )
                    .await?;

                Ok(json!({
                    "action": action,
                    "device": matched.alias,
                    "address": matched.address,
                    "status": "completed",
                }))
            }
            other => Err(SensorError::InvalidRequest(format!(
                "Unsupported Bluetooth action '{other}'. Expected: power_on, power_off, scan, connect, disconnect"
            ))),
        }
    }
}

/// Finds a Bluetooth device matching a MAC address, exact alias/name, or case-insensitive substring.
#[must_use]
pub fn find_matching_device<'a>(
    devices: &'a [BluetoothDevice],
    query: &str,
) -> Option<&'a BluetoothDevice> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }

    // 1. Exact MAC address or alias/name match
    if let Some(exact) = devices.iter().find(|d| {
        d.address.eq_ignore_ascii_case(&q)
            || d.alias.eq_ignore_ascii_case(&q)
            || d.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(&q))
    }) {
        return Some(exact);
    }

    // 2. Substring match on alias or name
    devices.iter().find(|d| {
        d.alias.to_ascii_lowercase().contains(&q)
            || d.name
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
    })
}

fn prop_string(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .map(ToString::to_string)
}

fn prop_bool(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<bool> {
    props.get(key).and_then(|v| bool::try_from(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_matching_device_by_mac_exact_and_substring() {
        let devices = vec![
            BluetoothDevice {
                path: "/org/bluez/hci0/dev_11_22_33_44_55_66".to_string(),
                address: "11:22:33:44:55:66".to_string(),
                name: Some("WH-1000XM5".to_string()),
                alias: "Sony Headphones".to_string(),
                paired: true,
                trusted: true,
                connected: false,
                icon: Some("audio-headphones".to_string()),
                rssi: Some(-52),
            },
            BluetoothDevice {
                path: "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF".to_string(),
                address: "AA:BB:CC:DD:EE:FF".to_string(),
                name: Some("Keychron K2".to_string()),
                alias: "Keychron K2".to_string(),
                paired: true,
                trusted: true,
                connected: true,
                icon: Some("input-keyboard".to_string()),
                rssi: None,
            },
        ];

        assert_eq!(
            find_matching_device(&devices, "11:22:33:44:55:66").map(|d| d.alias.as_str()),
            Some("Sony Headphones")
        );
        assert_eq!(
            find_matching_device(&devices, "sony").map(|d| d.address.as_str()),
            Some("11:22:33:44:55:66")
        );
        assert_eq!(
            find_matching_device(&devices, "wh-1000xm5").map(|d| d.alias.as_str()),
            Some("Sony Headphones")
        );
        assert!(find_matching_device(&devices, "nonexistent").is_none());
    }
}
