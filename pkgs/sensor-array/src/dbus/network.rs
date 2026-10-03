//! `NetworkManager` D-Bus client providing structured network telemetry.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

/// Summary of an active network interface/device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkDevice {
    /// Interface name (e.g. "enp1s0", "wlan0").
    pub interface: String,
    /// Device type description (e.g. "ethernet", "wifi", "loopback").
    pub device_type: String,
    /// Device state (e.g. "activated", "disconnected").
    pub state: String,
    /// IPv4 addresses associated with this device.
    pub ip4_addresses: Vec<String>,
    /// Default gateway if configured.
    pub gateway: Option<String>,
}

/// Primary active connection summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimaryConnection {
    /// Connection identifier / SSID / profile name.
    pub id: String,
    /// Connection type (e.g. "802-3-ethernet", "802-11-wireless").
    pub connection_type: String,
    /// Numeric connection state.
    pub state: u32,
}

/// Overall system network telemetry snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkStatus {
    /// Overall connectivity level ("full", "limited", "portal", "none", "unknown").
    pub connectivity: String,
    /// Global networking state description.
    pub state: String,
    /// Primary active connection details, if any.
    pub primary_connection: Option<PrimaryConnection>,
    /// List of detected network devices.
    pub devices: Vec<NetworkDevice>,
}

/// Client for communicating with `org.freedesktop.NetworkManager`.
#[derive(Debug, Clone)]
pub struct NetworkClient {
    system_conn: Connection,
}

impl NetworkClient {
    /// Creates a new `NetworkClient` connected to the system D-Bus.
    pub async fn new() -> Result<Self> {
        let system_conn = Connection::system()
            .await
            .map_err(|e| SensorError::Dbus(format!("Failed to connect to system bus: {e}")))?;

        Ok(Self { system_conn })
    }

    /// Fetches the current network telemetry from `NetworkManager`.
    pub async fn get_status(&self) -> Result<NetworkStatus> {
        let prop_reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                "/org/freedesktop/NetworkManager",
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.NetworkManager"),
            )
            .await
            .map_err(|e| {
                SensorError::Dbus(format!("Failed to query NetworkManager properties: {e}"))
            })?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) = prop_reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize NM properties: {e}")))?;

        let connectivity = match props
            .get("Connectivity")
            .and_then(|v| u32::try_from(v).ok())
        {
            Some(4) => "full",
            Some(3) => "limited",
            Some(2) => "portal",
            Some(1) => "none",
            _ => "unknown",
        }
        .to_string();

        let state = match props.get("State").and_then(|v| u32::try_from(v).ok()) {
            Some(70) => "connected-global",
            Some(60) => "connected-site",
            Some(50) => "connected-local",
            Some(40) => "connecting",
            Some(20) => "disconnected",
            Some(10) => "asleep",
            _ => "unknown",
        }
        .to_string();

        let primary_connection = if let Some(path_val) = props.get("PrimaryConnection") {
            if let Ok(path) = <&zbus::zvariant::ObjectPath<'_>>::try_from(path_val) {
                if path.as_str() == "/" {
                    None
                } else {
                    self.fetch_primary_connection(path.as_str()).await.ok()
                }
            } else {
                None
            }
        } else {
            None
        };

        let devices = self.fetch_devices().await.unwrap_or_default();

        Ok(NetworkStatus {
            connectivity,
            state,
            primary_connection,
            devices,
        })
    }

    async fn fetch_primary_connection(&self, path: &str) -> Result<PrimaryConnection> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.NetworkManager.Connection.Active"),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("Failed to query active connection: {e}")))?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) =
            reply.body().deserialize().map_err(|e| {
                SensorError::Dbus(format!("Failed to deserialize active connection: {e}"))
            })?;

        let id = props
            .get("Id")
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or("unknown")
            .to_string();

        let connection_type = props
            .get("Type")
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or("unknown")
            .to_string();

        let state = props
            .get("State")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        Ok(PrimaryConnection {
            id,
            connection_type,
            state,
        })
    }

    async fn fetch_devices(&self) -> Result<Vec<NetworkDevice>> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                "/org/freedesktop/NetworkManager",
                Some("org.freedesktop.NetworkManager"),
                "GetDevices",
                &(),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("GetDevices failed: {e}")))?;

        let (device_paths,): (Vec<OwnedObjectPath>,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize device paths: {e}")))?;

        let mut devices = Vec::new();
        for dev_path in device_paths {
            if let Ok(dev) = self.inspect_device(&dev_path).await {
                // Filter out loopback for succinct agent telemetry
                if dev.interface != "lo" {
                    devices.push(dev);
                }
            }
        }

        Ok(devices)
    }

    async fn inspect_device(&self, path: &OwnedObjectPath) -> Result<NetworkDevice> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.NetworkManager.Device"),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("GetAll device properties failed: {e}")))?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) =
            reply.body().deserialize().map_err(|e| {
                SensorError::Dbus(format!("Failed to deserialize device props: {e}"))
            })?;

        let interface = props
            .get("Interface")
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or("unknown")
            .to_string();

        let device_type_code = props
            .get("DeviceType")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let device_type = match device_type_code {
            1 => "ethernet",
            2 => "wifi",
            14 => "wireguard",
            30 => "veth",
            32 => "loopback",
            _ => "other",
        }
        .to_string();

        let state_code = props
            .get("State")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let state = match state_code {
            100 => "activated",
            40 => "disconnected",
            50 => "prepare",
            60 => "config",
            70 => "need-auth",
            80 => "ip-config",
            90 => "ip-check",
            _ => "unmanaged",
        }
        .to_string();

        let mut ip4_addresses = Vec::new();
        let mut gateway = None;

        if let Some(ip4_val) = props.get("Ip4Config") {
            if let Ok(ip4_path) = <&zbus::zvariant::ObjectPath<'_>>::try_from(ip4_val) {
                if ip4_path.as_str() != "/" {
                    if let Ok((addrs, gw)) = self.inspect_ip4_config(ip4_path.as_str()).await {
                        ip4_addresses = addrs;
                        gateway = gw;
                    }
                }
            }
        }

        Ok(NetworkDevice {
            interface,
            device_type,
            state,
            ip4_addresses,
            gateway,
        })
    }

    async fn inspect_ip4_config(&self, path: &str) -> Result<(Vec<String>, Option<String>)> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.NetworkManager.IP4Config"),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("GetAll IP4Config failed: {e}")))?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) =
            reply
                .body()
                .deserialize()
                .map_err(|e| SensorError::Dbus(format!("Failed to deserialize IP4Config: {e}")))?;

        let gateway = props
            .get("Gateway")
            .and_then(|v| <&str>::try_from(v).ok())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let mut addresses = Vec::new();
        if let Some(addr_data_val) = props.get("AddressData") {
            if let Ok(arr) = <&zbus::zvariant::Array<'_>>::try_from(addr_data_val) {
                for elem in arr.inner() {
                    if let Ok(dict) = <&zbus::zvariant::Dict<'_, '_>>::try_from(elem) {
                        let mut addr = None;
                        let mut prefix = None;
                        for (k, v) in dict.iter() {
                            if let Ok(key_str) = <&str>::try_from(k) {
                                if key_str == "address" {
                                    addr = <&str>::try_from(v).ok();
                                } else if key_str == "prefix" {
                                    prefix = u32::try_from(v).ok();
                                }
                            }
                        }
                        if let (Some(a), Some(p)) = (addr, prefix) {
                            addresses.push(format!("{a}/{p}"));
                        }
                    }
                }
            }
        }

        Ok((addresses, gateway))
    }
}
