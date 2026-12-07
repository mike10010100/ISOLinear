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

//! # `ISOLinear` Holodeck Engine
//!
//! Sandboxed ephemeral execution environments via Bubblewrap (`bwrap`) and
//! declarative NixOS `MicroVM` simulations (`nixos-rebuild build-vm`).
//!
//! Enforces host inviolability and blast-radius containment for autonomous AI agents.

pub mod error;
pub mod sandbox;
pub mod session;
pub mod simulation;
pub mod synth;
pub mod worktree;

pub use error::{HolodeckError, Result};
pub use sandbox::{
    discover_bwrap, run_sandbox, spawn_sandbox_detached, ResourceLimits, SandboxConfig,
    SandboxOutput, DEFAULT_MAX_OUTPUT_BYTES,
};
pub use session::{WorktreeSessionDestroyResult, WorktreeSessionInfo, WorktreeSessionManager};
pub use simulation::{build_microvm, discover_nix, simulate_vm, VmTestConfig, VmTestResult};
pub use synth::{
    run_synthesized_sandbox, synthesize_flake_nix, synthesize_shell_nix, validate_package_name,
    SynthConfig, SynthResult,
};
pub use worktree::{EphemeralWorktree, GitWorktreeConfig};
