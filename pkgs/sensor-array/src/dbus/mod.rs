//! D-Bus interfaces for system telemetry (systemd, `NetworkManager`, `UPower`).

pub mod network;
pub mod power;
pub mod systemd;

pub use network::{NetworkClient, NetworkDevice, NetworkStatus, PrimaryConnection};
pub use power::{PowerClient, PowerDevice, PowerStatus};
pub use systemd::{SystemdClient, SystemdScope, UnitDetails, UnitSummary};
