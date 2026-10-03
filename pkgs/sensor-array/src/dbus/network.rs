//! `NetworkManager` D-Bus client providing structured network telemetry.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::zvariant::{OwnedObjectPath, Value};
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

/// Active VPN or `WireGuard` connection details.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnConnection {
    /// Connection profile identifier.
    pub id: String,
    /// Connection type description (e.g. "vpn", "wireguard").
    pub connection_type: String,
    /// Numeric connection state.
    pub state: u32,
}

/// Discovered wireless access point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessPointInfo {
    /// Network SSID.
    pub ssid: String,
    /// Signal strength percentage (0-100).
    pub strength: u8,
    /// Radio frequency in MHz.
    pub frequency_mhz: u32,
    /// Hardware BSSID MAC address.
    pub bssid: String,
    /// Security protocol ("WPA2/WPA3", "WPA", "WEP", "Open").
    pub security: String,
}

/// Result of a Wi-Fi scan operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WifiScanResult {
    /// Interface name of the wireless device used for the scan.
    pub device: Option<String>,
    /// Discovered access points sorted by signal strength.
    pub access_points: Vec<AccessPointInfo>,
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
    /// Active VPN connections, if any.
    pub vpn_connections: Vec<VpnConnection>,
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

        let vpn_connections = self.fetch_active_vpns().await;
        let devices = self.fetch_devices().await.unwrap_or_default();

        Ok(NetworkStatus {
            connectivity,
            state,
            primary_connection,
            vpn_connections,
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
            5 => "bluetooth",
            10 => "bond",
            11 => "vlan",
            13 => "bridge",
            14 => "generic",
            16 => "tun",
            20 => "veth",
            29 => "wireguard",
            30 => "wifi-p2p",
            32 => "loopback",
            _ => "other",
        }
        .to_string();

        let state_code = props
            .get("State")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let state = match state_code {
            10 => "unmanaged",
            20 => "unavailable",
            30 => "disconnected",
            40 => "prepare",
            50 => "config",
            60 => "need-auth",
            70 => "ip-config",
            80 => "ip-check",
            90 => "secondaries",
            100 => "activated",
            110 => "deactivating",
            120 => "failed",
            _ => "unknown",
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

        // 1. Primary: Parse modern AddressData (aa{sv})
        if let Some(addr_data_val) = props.get("AddressData") {
            if let Ok(entries) = Value::from(addr_data_val.clone())
                .downcast::<Vec<HashMap<String, zbus::zvariant::OwnedValue>>>()
            {
                for entry in entries {
                    let addr = entry.get("address").and_then(|v| <&str>::try_from(v).ok());
                    let prefix = entry.get("prefix").and_then(|v| u32::try_from(v).ok());
                    if let (Some(a), Some(p)) = (addr, prefix) {
                        addresses.push(format!("{a}/{p}"));
                    }
                }
            }
        }

        // 2. Fallback: Parse legacy Addresses property (aau) if AddressData was empty
        if addresses.is_empty() {
            if let Some(addrs_val) = props.get("Addresses") {
                if let Ok(raw_addrs) = Value::from(addrs_val.clone()).downcast::<Vec<Vec<u32>>>() {
                    for entry in raw_addrs {
                        if entry.len() >= 2 {
                            let ip = std::net::Ipv4Addr::from(entry[0].to_ne_bytes());
                            let prefix = entry[1];
                            addresses.push(format!("{ip}/{prefix}"));
                        }
                    }
                }
            }
        }

        Ok((addresses, gateway))
    }

    async fn fetch_active_vpns(&self) -> Vec<VpnConnection> {
        let Ok(reply) = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                "/org/freedesktop/NetworkManager",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.freedesktop.NetworkManager", "ActiveConnections"),
            )
            .await
        else {
            return Vec::new();
        };

        let Ok((val,)): std::result::Result<(zbus::zvariant::OwnedValue,), _> =
            reply.body().deserialize()
        else {
            return Vec::new();
        };

        let Ok(paths) = Value::from(val).downcast::<Vec<OwnedObjectPath>>() else {
            return Vec::new();
        };

        let mut vpns = Vec::new();
        for path in paths {
            if let Ok(reply) = self
                .system_conn
                .call_method(
                    Some("org.freedesktop.NetworkManager"),
                    path.as_str(),
                    Some("org.freedesktop.DBus.Properties"),
                    "GetAll",
                    &("org.freedesktop.NetworkManager.Connection.Active"),
                )
                .await
            {
                if let Ok((props,)) = reply
                    .body()
                    .deserialize::<(HashMap<String, zbus::zvariant::OwnedValue>,)>()
                {
                    let is_vpn = props
                        .get("Vpn")
                        .and_then(|v| bool::try_from(v).ok())
                        .unwrap_or(false);
                    let conn_type = props
                        .get("Type")
                        .and_then(|v| <&str>::try_from(v).ok())
                        .unwrap_or("");
                    if is_vpn || conn_type == "vpn" || conn_type == "wireguard" {
                        let id = props
                            .get("Id")
                            .and_then(|v| <&str>::try_from(v).ok())
                            .unwrap_or("unknown")
                            .to_string();
                        let state = props
                            .get("State")
                            .and_then(|v| u32::try_from(v).ok())
                            .unwrap_or(0);
                        vpns.push(VpnConnection {
                            id,
                            connection_type: conn_type.to_string(),
                            state,
                        });
                    }
                }
            }
        }
        vpns
    }

    async fn find_wifi_device(&self) -> Result<Option<(OwnedObjectPath, String)>> {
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

        for dev_path in device_paths {
            let prop_reply = self
                .system_conn
                .call_method(
                    Some("org.freedesktop.NetworkManager"),
                    dev_path.as_str(),
                    Some("org.freedesktop.DBus.Properties"),
                    "GetAll",
                    &("org.freedesktop.NetworkManager.Device"),
                )
                .await;

            if let Ok(reply) = prop_reply {
                if let Ok((props,)) = reply
                    .body()
                    .deserialize::<(HashMap<String, zbus::zvariant::OwnedValue>,)>()
                {
                    let dev_type = props
                        .get("DeviceType")
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or(0);
                    if dev_type == 2 {
                        // NM_DEVICE_TYPE_WIFI
                        let iface = props
                            .get("Interface")
                            .and_then(|v| <&str>::try_from(v).ok())
                            .unwrap_or("wlan0")
                            .to_string();
                        return Ok(Some((dev_path, iface)));
                    }
                }
            }
        }
        Ok(None)
    }

    async fn parse_access_point(&self, ap_path: &OwnedObjectPath) -> Option<AccessPointInfo> {
        let prop_reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                ap_path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.NetworkManager.AccessPoint"),
            )
            .await
            .ok()?;

        let (ap_props,): (HashMap<String, zbus::zvariant::OwnedValue>,) =
            prop_reply.body().deserialize().ok()?;

        let ssid = ap_props
            .get("Ssid")
            .and_then(|v| Value::from(v.clone()).downcast::<Vec<u8>>().ok())
            .map(|b: Vec<u8>| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default();

        if ssid.is_empty() {
            return None;
        }

        let strength = ap_props
            .get("Strength")
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(0);

        let frequency_mhz = ap_props
            .get("Frequency")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let bssid = ap_props
            .get("HwAddress")
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or("")
            .to_string();

        let rsn_flags = ap_props
            .get("RsnFlags")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let wpa_flags = ap_props
            .get("WpaFlags")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let flags = ap_props
            .get("Flags")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let security = if rsn_flags > 0 {
            "WPA2/WPA3"
        } else if wpa_flags > 0 {
            "WPA"
        } else if flags > 0 {
            "WEP"
        } else {
            "Open"
        }
        .to_string();

        Some(AccessPointInfo {
            ssid,
            strength,
            frequency_mhz,
            bssid,
            security,
        })
    }

    /// Scans for wireless access points via `NetworkManager`.
    pub async fn scan_wifi(&self) -> Result<WifiScanResult> {
        let Some((wifi_path, wifi_iface)) = self.find_wifi_device().await? else {
            return Ok(WifiScanResult {
                device: None,
                access_points: Vec::new(),
            });
        };

        // Request a fresh Wi-Fi scan (best-effort; ignore errors if already scanning or rate-limited)
        let _ = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                wifi_path.as_str(),
                Some("org.freedesktop.NetworkManager.Device.Wireless"),
                "RequestScan",
                &(HashMap::<&str, Value<'_>>::new()),
            )
            .await;

        // Query access points
        let ap_reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.NetworkManager"),
                wifi_path.as_str(),
                Some("org.freedesktop.NetworkManager.Device.Wireless"),
                "GetAllAccessPoints",
                &(),
            )
            .await;

        let Ok(reply) = ap_reply else {
            return Ok(WifiScanResult {
                device: Some(wifi_iface),
                access_points: Vec::new(),
            });
        };

        let Ok((ap_paths,)) = reply.body().deserialize::<(Vec<OwnedObjectPath>,)>() else {
            return Ok(WifiScanResult {
                device: Some(wifi_iface),
                access_points: Vec::new(),
            });
        };

        let mut access_points = Vec::new();
        for ap_path in ap_paths {
            if let Some(ap_info) = self.parse_access_point(&ap_path).await {
                access_points.push(ap_info);
            }
        }

        access_points.sort_by_key(|a| std::cmp::Reverse(a.strength));

        Ok(WifiScanResult {
            device: Some(wifi_iface),
            access_points,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{OwnedValue, Value};

    #[test]
    fn test_address_data_deserialization() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut map: HashMap<String, Value<'_>> = HashMap::new();
        map.insert("address".to_string(), Value::from("192.168.86.51"));
        map.insert("prefix".to_string(), Value::from(24u32));

        let raw_entries = vec![map];
        let val = Value::from(raw_entries);
        let owned = OwnedValue::try_from(val)?;

        let entries = Value::from(owned).downcast::<Vec<HashMap<String, OwnedValue>>>()?;
        assert_eq!(entries.len(), 1);
        let addr = <&str>::try_from(&entries[0]["address"])?;
        let prefix = u32::try_from(&entries[0]["prefix"])?;
        assert_eq!(addr, "192.168.86.51");
        assert_eq!(prefix, 24);
        Ok(())
    }
}
