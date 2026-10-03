//! `UPower` D-Bus client providing battery and power state telemetry.

use crate::error::{Result, SensorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

/// Summary of a power device (e.g. Battery, AC adapter, UPS).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerDevice {
    /// Object path on D-Bus.
    pub path: String,
    /// Device type description ("battery", "line-power", "ups", "other").
    pub device_type: String,
    /// Current power state ("charging", "discharging", "full", "empty", "unknown").
    pub state: String,
    /// Battery charge percentage (0.0 - 100.0).
    pub percentage: f64,
    /// Whether the device is physically present.
    pub is_present: bool,
    /// Estimated seconds remaining until battery is exhausted, if discharging.
    pub time_to_empty: Option<i64>,
    /// Estimated seconds remaining until battery is fully charged, if charging.
    pub time_to_full: Option<i64>,
    /// Instantaneous energy transfer rate in Watts.
    pub energy_rate: Option<f64>,
}

/// System-wide power status summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerStatus {
    /// Whether the system is currently running on battery power.
    pub on_battery: bool,
    /// Whether the laptop lid is closed (if a lid switch exists).
    pub lid_is_closed: bool,
    /// Detected power supply and peripheral devices.
    pub devices: Vec<PowerDevice>,
}

/// Client for communicating with `org.freedesktop.UPower`.
#[derive(Debug, Clone)]
pub struct PowerClient {
    system_conn: Connection,
}

impl PowerClient {
    /// Creates a new `PowerClient` connected to the system D-Bus.
    pub async fn new() -> Result<Self> {
        let system_conn = Connection::system()
            .await
            .map_err(|e| SensorError::Dbus(format!("Failed to connect to system bus: {e}")))?;

        Ok(Self { system_conn })
    }

    /// Fetches the current system power and battery status.
    pub async fn get_status(&self) -> Result<PowerStatus> {
        let prop_reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.UPower"),
                "/org/freedesktop/UPower",
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.UPower"),
            )
            .await;

        let props: HashMap<String, zbus::zvariant::OwnedValue> = match prop_reply {
            Ok(reply) => reply.body().deserialize().unwrap_or_default(),
            Err(_) => {
                // If UPower service is not available (e.g. headless or virtual environment),
                // return safe default values.
                return Ok(PowerStatus {
                    on_battery: false,
                    lid_is_closed: false,
                    devices: Vec::new(),
                });
            }
        };

        let on_battery = props
            .get("OnBattery")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);

        let lid_is_closed = props
            .get("LidIsClosed")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);

        let devices = self.fetch_devices().await.unwrap_or_default();

        Ok(PowerStatus {
            on_battery,
            lid_is_closed,
            devices,
        })
    }

    async fn fetch_devices(&self) -> Result<Vec<PowerDevice>> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.UPower"),
                "/org/freedesktop/UPower",
                Some("org.freedesktop.UPower"),
                "EnumerateDevices",
                &(),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("EnumerateDevices failed: {e}")))?;

        let (device_paths,): (Vec<OwnedObjectPath>,) = reply
            .body()
            .deserialize()
            .map_err(|e| SensorError::Dbus(format!("Failed to deserialize UPower devices: {e}")))?;

        let mut devices = Vec::new();
        for dev_path in device_paths {
            if let Ok(dev) = self.inspect_device(&dev_path).await {
                devices.push(dev);
            }
        }

        Ok(devices)
    }

    async fn inspect_device(&self, path: &OwnedObjectPath) -> Result<PowerDevice> {
        let reply = self
            .system_conn
            .call_method(
                Some("org.freedesktop.UPower"),
                path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.freedesktop.UPower.Device"),
            )
            .await
            .map_err(|e| SensorError::Dbus(format!("GetAll device properties failed: {e}")))?;

        let (props,): (HashMap<String, zbus::zvariant::OwnedValue>,) =
            reply.body().deserialize().map_err(|e| {
                SensorError::Dbus(format!("Failed to deserialize UPower device: {e}"))
            })?;

        let type_code = props
            .get("Type")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let device_type = match type_code {
            1 => "line-power",
            2 => "battery",
            3 => "ups",
            4 => "monitor",
            5 => "mouse",
            6 => "keyboard",
            _ => "other",
        }
        .to_string();

        let state_code = props
            .get("State")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);

        let state = match state_code {
            1 => "charging",
            2 => "discharging",
            3 => "empty",
            4 => "fully-charged",
            5 => "pending-charge",
            6 => "pending-discharge",
            _ => "unknown",
        }
        .to_string();

        let percentage = props
            .get("Percentage")
            .and_then(|v| f64::try_from(v).ok())
            .unwrap_or(0.0);

        let is_present = props
            .get("IsPresent")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);

        let time_to_empty = props
            .get("TimeToEmpty")
            .and_then(|v| i64::try_from(v).ok())
            .filter(|&t| t > 0);

        let time_to_full = props
            .get("TimeToFull")
            .and_then(|v| i64::try_from(v).ok())
            .filter(|&t| t > 0);

        let energy_rate = props
            .get("EnergyRate")
            .and_then(|v| f64::try_from(v).ok())
            .filter(|&r| r > 0.0);

        Ok(PowerDevice {
            path: path.as_str().to_string(),
            device_type,
            state,
            percentage,
            is_present,
            time_to_empty,
            time_to_full,
            energy_rate,
        })
    }
}
