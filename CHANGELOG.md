## [0.5.7] - 2026-11-07

### Dependencies

- Bump `rusqlite` from 0.40.2 to 0.41.1.

---

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.5.6] - 2026-11-02

### Fixed

- **Sandbox Defense-in-Depth (`pkgs/holodeck`)**: Validate all `ro_binds` and `rw_binds` host source paths via `validate_workspace_path` and reject dangerous dynamic-linker/shell-startup environment variable keys (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `LD_AUDIT`, `LD_DEBUG`, `BASH_ENV`, `ENV`) directly inside `holodeck::sandbox::run_sandbox` and CLI `--env` parsing.
- **MCP Transport Hardening (`pkgs/sensor-array`)**: Bound per-line JSON-RPC reads on `stdio` and Unix domain socket connections (`MAX_MCP_LINE_BYTES = 1 MiB`) via `read_bounded_line` to prevent oversized single-line payloads from exhausting daemon memory.
- **Scenario A/B & Proposal Truthfulness (`pkgs/agent-bridge`)**: Pre-validate proposed Nix modules with `nix-instantiate --parse` before `holodeck_test_vm` in Scenario A, apply real worktree transformations inside `holodeck_exec` in Scenario B, and report `SKIPPED (Target Unchanged)` when `git apply` does not match an explicit target repository path.
- **Hyprland Keybindings (`home/modules/desktop/hyprland.nix`)**: Resolve keybinding collision between `togglesplit` (`SUPER + SHIFT + J`) and `focus down` (`SUPER + j`).

## [0.5.5] - 2026-11-02

### Fixed

- **Security (`pkgs/holodeck`)**: Remove unsandboxed host execution fallback (`run_clean_env_fallback`) in `holodeck::synth::run_synthesized_sandbox` and `--share-net` retry in `holodeck::sandbox::run_sandbox` so sandbox failures fail closed rather than executing on the host or sharing the host network namespace.
- **Agent Planner & Proposals (`pkgs/agent-bridge`)**: Dynamically extract requested systemd service names and Nix module paths in `handle_system_modification_scenario` and `execute_approved_proposal`, compute real unified diff line statistics in `apply_git_patch`, query both `user` and `system` scopes during Yellow Alert telemetry and triage, and persist `SessionStore` (`session.json`) and `ProposalStore` (`proposals/` and `proposals/ledger/`) in durable `~/.local/state/isolinear` across reboots/upgrades.
- **Yellow Alert Watcher (`pkgs/sensor-array`)**: Isolate per-unit journal log excerpts in `scan_and_record_failed_units` (`process_unit_snapshot_with_log_map`) when multiple systemd units fail within the same polling interval.
- **NixOS Impermanence & Storage (`modules/`, `flake.nix`)**: Persist all six allowlisted developer workspace directories (`workspace`, `src`, `git`, `projects`, `dev`, `code`) in `modules/core/impermanence.nix`, scope `simpledrm` blacklisting and `AQ_NO_MODIFIERS` strictly to virtualized targets (`specialisation.vm` and `.#vm`), and wire `config.isolinear.storage.*` into `disko.nix` imports.
- **Linter & CLI Consistency (`pkgs/isolinear-core`, `pkgs/agent-bridge`, `README.md`, `ONTOLOGY_REVIEW.md`)**: Enforce `#![forbid(unsafe_code)]` and strict Clippy lints in `isolinear-core` and `agent-bridge`, enable `--version` on `isolinear-agent`, document all 18 MCP tools in `README.md`, and refresh `ONTOLOGY_REVIEW.md`.

## [0.5.4] - 2026-11-01

### Changed

- **Security / Dependencies**: Bump `tokio` from `1.54.0` to `1.54.1` in `Cargo.lock`.

## [0.5.3] - 2026-11-01

### Changed

- **Security / Dependencies**: Bump `rustls` from `0.23.45` to `0.23.46` in `Cargo.lock`.

## [0.5.2] - 2026-11-01

### Changed

- **Dependencies (`pkgs/sensor-array`)**: Upgrade `zbus` from `5.19.0` to `6.2.0` and migrate D-Bus/media clients from deprecated `zbus::zvariant` type aliases to top-level `zbus` 6.x types (`ObjectPath`, `OwnedObjectPath`, `Variant`, `OwnedVariant`).

## [0.5.1] - 2026-11-01

### Changed

- **Dependencies**: Bump `tokio` to `1.54.0` in `Cargo.lock`.

## [0.5.0] - 2026-10-19

### Added

- **Live Ephemeral Environment Synthesis (`pkgs/holodeck/src/synth.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Added `holodeck::synth` (`SynthConfig`, `SynthResult`, `validate_package_name`, `synthesize_shell_nix`, `resolve_package_bin_dirs`, `run_synthesized_sandbox`) to synthesize declarative `shell.nix` expressions from package lists, resolve `/nix/store/.../bin` paths offline, and execute inside hermetic Bubblewrap (`bwrap`) containers without polluting the host workspace.
  - Added strict package-identifier allowlist and Nix keyword validation (`validate_package_name`) to block shell metacharacter, path traversal, and Nix expression injection attacks.
  - Added `holodeck synthesize --packages <PKG,...> [--workspace <DIR>] [--save] [--json] [-- <COMMAND>...]` CLI subcommand.
  - Exposed in-process `holodeck_synthesize` MCP tool in `sensor-array` and semantic intent expansion for `"synthesize"`, `"environment"`, `"toolchain"`, and `"packages"` in `pkgs/sensor-array/src/timeline/semantic.rs`.
  - Added conversational synthesis in `isolinear-agent` (*"Computer, spin up a holodeck with..."*) that stages a `PendingProposal` (`save_synthesized_env`) to persist the verified `shell.nix` upon `"Computer, engage"` and cleanly revert/remove it upon `"Computer, undo that"`.

## [0.4.0] - 2026-10-19

### Added

- **Instantaneous Time-Travel / Undo Engine (`pkgs/agent-bridge/src/proposal.rs`, `pkgs/agent-bridge/src/session.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Added reversible `ExecutionLedgerEntry` persistence (`$XDG_RUNTIME_DIR/isolinear/proposals/ledger/`) to `ProposalStore`, recording every applied Git patch, NixOS module snapshot, and systemd unit recovery in LIFO order.
  - Added `reverse_unified_diff_in_repo` (`git -C <repo> apply -R`) and `undo_last_proposal` (`UndoOutcome`) to atomically revert applied Git patches and NixOS workspace file modifications and record `audit_rollback` events in Universal Memory (`timeline.db`).
  - Added `isolinear-agent undo [--id <ID>] [--list]` CLI subcommand, `apply --action undo`, LLM tool `undo_last_action`, and conversational intent resolution (*"Computer, undo that"*, *"Revert that patch"*, *"Roll back"*).
  - Updated Quickshell Ambient HUD (`home/modules/desktop/hud/shell.qml`) with an interactive `[ ↺ UNDO ]` button and `↺ REVERTED` status badge on applied action cards.
  - Added semantic search intent expansion for `"undo"`, `"rollback"`, `"revert"`, and `"time-travel"` in `pkgs/sensor-array/src/timeline/semantic.rs`.

## [0.3.0] - 2026-10-19

### Added

- **Proactive "Yellow Alert" Self-Diagnosis (`pkgs/sensor-array/src/watcher.rs`, `pkgs/agent-bridge/src/telemetry.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Automatic journal log capture and root-cause hypothesis synthesis (`diagnose_unit_failure`) in `sensor-array` whenever a systemd unit enters `failed` state.
  - Extended `HudTelemetry` with `alert_level` (`"nominal"` | `"yellow"`), `failed_units`, and `alert_summary` (`resolve_active_failed_units`), automatically staging a ready-to-apply Yellow Alert remediation proposal in `ProposalStore`.
  - Added `isolinear-agent triage` subcommand and conversational triage routing (*"Computer, status report"*, *"Yellow alert"*, *"What's wrong?"*) via `handle_yellow_alert_triage`.
  - Added transactional `restart_systemd_unit` execution in `execute_approved_proposal` (`pkgs/agent-bridge/src/proposal.rs`), dispatching D-Bus `systemd_restart_unit` and logging `service_recovery` to `timeline.db` to clear the Yellow Alert back to `SENSOR ARRAY // NOMINAL`.
  - Updated Quickshell Ambient HUD (`home/modules/desktop/hud/shell.qml`) with a pulsing amber **LCARS Yellow Alert Indicator Pill** in the persistent top bar and `yellow_alert` diagnostic card styling.

## [0.2.0] - 2026-10-19

### Added

- **First-Principles Architectural Vision (`VISION.md`)**: Comprehensive manifesto defining the "Star Trek Computer" paradigm, the Four ISOLinear Axioms, the Bottom-Up 5-Layer OS Anatomy, and the 5 Core Human-Computer Interaction Loops, cross-linked in `README.md` and `PRD.md`.
- **Transactional Proposal Engine & Unified LLM/Heuristic Cards (`pkgs/agent-bridge/src/proposal.rs`)**: Stage verified Git patches and NixOS system modifications in `ProposalStore`, expose `propose_action_card` as a first-class LLM tool, and execute real transactional application (`git apply --3way` and `pkexec nixos-rebuild switch` with pre-change generation recording in `timeline.db` and dry-run fallback) via `isolinear-agent apply`.
- **Omniscient Universal Memory (`pkgs/sensor-array/src/watcher.rs`, `home/modules/default.nix`)**: Background systemd unit failure & recovery watcher in `sensor-array` plus a lightweight, non-blocking Bash `PROMPT_COMMAND` failure hook (`isolinear-agent record-shell-failure`) that records failed interactive shell commands (`exit != 0`, excluding `130` SIGINT) to `timeline.db`.
- **Stateful Multi-Turn Session Context (`pkgs/agent-bridge/src/session.rs`)**: Persistent multi-turn conversation history, active service/workspace focus tracking, and conversational follow-up resolution (*"Show me its logs"*, *"Restart it"*, *"Computer, engage"*, *"Make it so"*), plus `isolinear-agent session [--clear]`.
- **Toggle Push-to-Talk Voice Pipeline & Live HUD State (`pkgs/agent-bridge/src/voice.rs`, `home/modules/desktop/hud/shell.qml`)**: PID-coordinated toggle voice recording (`isolinear-agent voice [--stop]`, 15s max ceiling), live Quickshell HUD `"listening"` state (`setListening`), and interactive `[Transmit Now]` / `Enter` immediate transcription trigger.

## [0.1.0] - 2026-10-15

### Added

- **Core Architecture & Workspace (`isolinear-core`)**: Shared domain primitives, typed error models, and path canonicalization security guards.
- **Sandboxed Execution & Simulation Engine (`holodeck`)**: Ephemeral Bubblewrap (`bwrap`) container sandboxing, detached Git worktree isolation with automated patch diff capture, and NixOS MicroVM simulation harness.
- **MCP Telemetry & Control Daemon (`sensor-array`)**: Direct D-Bus system introspection, in-process `holodeck` integration, and SQLite FTS5 + semantic Universal Memory timeline.
- **Ambient HUD & Agent Orchestrator (`agent-bridge`)**: Streaming LLM backend with autonomous MCP tool calling, interactive HUD confirmation cards, diff viewer, and heuristic fallback.
- **Declarative NixOS System (`flake.nix`, `modules/`, `hosts/`)**: Hermetic Nix flake derivations, impermanence root filesystem layout (`disko.nix`), workstation/VM/ISO targets, and CI/branch-protection governance scripts.
