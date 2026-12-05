#![deny(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    missing_docs,
    rust_2018_idioms
)]
#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc)]

//! # `ISOLinear` Sensor Array Daemon
//!
//! Agent-native OS telemetry and control daemon exposing systemd, `NetworkManager`,
//! `UPower`, and Hyprland state over the Model Context Protocol (MCP).
//!
//! Follows the Rust Best Practices Blueprint for zero production panics,
//! strict linting, and defensive concurrency.

pub mod dbus;
pub mod error;
pub mod hyprland;
pub mod mcp;
pub mod media;
pub mod timeline;
pub mod tools;
pub mod watcher;

pub use error::{Result, SensorError};
pub use mcp::{run_socket, run_stdio, McpServer};
pub use timeline::{TimelineEntry, TimelineFilter, TimelineStore, MAX_TIMELINE_ROWS};
pub use tools::{is_audit_worthy_tool, is_unit_allowed_for_restart, ToolRegistry};
pub use watcher::{
    process_unit_snapshot, scan_and_record_failed_units, spawn_systemd_failure_watcher,
};
