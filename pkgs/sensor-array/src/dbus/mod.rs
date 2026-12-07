//! D-Bus interfaces for system telemetry and control (systemd, `NetworkManager`, `UPower`, `BlueZ`).

pub mod bluetooth;
pub mod network;
pub mod power;
pub mod systemd;

pub use bluetooth::{BluetoothAdapter, BluetoothClient, BluetoothDevice, BluetoothStatus};
pub use network::{NetworkClient, NetworkDevice, NetworkStatus, PrimaryConnection};
pub use power::{PowerClient, PowerDevice, PowerStatus};
pub use systemd::{SystemdClient, SystemdScope, UnitDetails, UnitSummary};
