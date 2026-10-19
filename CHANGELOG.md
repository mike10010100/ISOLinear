# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
