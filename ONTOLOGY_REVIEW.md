# Bottom-Up Ontological Review: ISOLinear (`v0.5.5`)

**Date**: 2026-11-02  
**Scope**: Full-stack ontological, architectural, and empirical (`real-testing`) review of the `ISOLinear` repository across Layer 0 (`isolinear-core`), Layer 1 (NixOS Flake, Disko, Impermanence, Home-Manager), Layer 2 (`holodeck`), Layer 3 (`sensor-array`), Layer 4 (`agent-bridge` + Quickshell HUD), and Layer 5 (`timeline.db` Universal Memory).

---

## 1. First Principles & Teleological Foundation

### 1.1 The Problem: Collapse of the 1970s Teletype Assumption
Traditional POSIX operating systems assume a human operator typing imperative commands into a stateful root filesystem and reading unstructured ASCII byte streams (`stdout`/`stderr`). Under autonomous AI agents, this ontology fails in three ways:
1. **Unbounded Blast Radius**: Imperative package/file mutations (`rm`, `chmod`, `pip`, `systemctl`) execute directly on the host with access to personal credentials (`~/.ssh`, `~/.gnupg`).
2. **Brittle Text Scraping**: Agents are forced to regex-parse human CLI output (`wpctl`, `nmcli`, `ps`) instead of querying typed system schemas.
3. **Siloed Terminal UX & Opaque State**: AI interaction is trapped in terminal windows without compositor awareness or transactional rollback.

### 1.2 The Goal: The 24th-Century *Star Trek* Ship's Computer
ISOLinear replaces the teletype model with four foundational axioms:
- **Axiom I (Pure-Functional Host — Layer 1)**: The OS is a pure function of a Nix Flake ($\text{Flake}(\text{inputs}) \to \text{Generation}_N$) backed by Disko GPT/LUKS2/Btrfs and Stage-1 initrd ephemeral root resets (`erase-root.service`).
- **Axiom II (Speculative Quarantine — Layer 2)**: Untrusted code, synthesized package environments, and OS configuration changes execute inside rootless Bubblewrap (`bwrap --unshare-all`) containers, detached Git worktrees (`EphemeralWorktree`), or headless QEMU MicroVMs (`holodeck test-vm`) before touching the host.
- **Axiom III (Typed Telemetry Bus — Layer 3)**: System introspection and control occur over 18 strongly-typed Model Context Protocol (MCP) JSON-RPC 2.0 tools backed by `zbus` D-Bus proxies, Wayland IPC sockets, and in-process library calls.
- **Axiom IV (Ambient Symbiosis & Omniscient Memory — Layers 4 & 5)**: The operator interacts via a Wayland Layer-Shell HUD (`SUPER + Space`) and push-to-talk voice (`SUPER + C`), backed by transactional approval cards (*"Computer, engage"*), a LIFO Time-Travel Execution Ledger (*"Computer, undo that"*), and a local SQLite WAL + FTS5 + semantic-expansion event store (`timeline.db`).

---

## 2. Bottom-Up Ontological Taxonomy (Layer 0 → Layer 5)

### Layer 0: Foundational Primitives (`pkgs/isolinear-core`)
- **Crate**: `isolinear-core` (`#![forbid(unsafe_code)]`, strict Clippy `all`/`pedantic`/`nursery`/`unwrap_used`/`expect_used`/`panic` denial).
- **Key Entities**:
  - `SandboxProfile` & `ProfileConfig`: Shared sandbox configuration schema supporting both `camelCase` (NixOS `/etc/holodeck/profiles.json`) and `snake_case` serde deserialization, enforcing mutual exclusion between `workspace` and `worktree`.
  - `validate_workspace_path`: Component-by-component path validator enforcing a 40-hop symlink limit (`MAX_SYMLINK_HOPS = 40`), rejecting secret dot-directories (`~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.kube`, etc.) at every intermediate symlink target, blocking system roots (`/etc`, `/nix`, `/var`, `/proc`, `/sys`, `/dev`), and restricting mounts to `/tmp` or `$HOME/{workspace,src,git,projects,dev,code}`.
  - `IsolinearError` & `WorkspaceError`: `thiserror` domain error hierarchy preserving source errors via `#[from]`.

### Layer 1: Pure-Functional OS Substrate (`flake.nix`, `disko.nix`, `modules/`, `hosts/`, `home/`)
- **Storage & Impermanence (`disko.nix`, `modules/core/impermanence.nix`)**:
  - GPT partition table with `2G` ESP (`/boot`, `vfat`, `umask=0077`) and `100%` LUKS2 container (`cryptroot`) housing a Btrfs filesystem with `/root` (ephemeral `/` wiped every boot), `/persist` (durable state), `/nix` (Nix store), and `/swap` (`16G` swapfile).
  - `boot.initrd.systemd.services.erase-root` snapshots `/root` to `/old_roots/<timestamp>`, prunes snapshots older than 14 days, and creates a clean `/root` subvolume before `sysroot.mount`.
  - `environment.persistence."/persist"` binds system state and all six allowlisted developer workspace directories (`workspace`, `src`, `git`, `projects`, `dev`, `code`) alongside explicit user secrets (`.ssh`, `.gnupg`, `.local/share/keyrings`).
- **Unified NixOS Module Schema (`modules/isolinear.nix`)**:
  - Centralizes `options.isolinear.{user,storage,impermanence,desktop,holodeck,sensorArray,agentBridge}` and wires `config.isolinear.storage.{targetDisk,luksMapperName}` into `disko.nix`.
  - Bare-metal `workstation` preserves `simpledrm` for early initrd LUKS passphrase prompts, while `specialisation.vm` and `nixosConfigurations.vm` blacklist `simpledrm` and set `AQ_NO_MODIFIERS = "1"` for QEMU `virtio_gpu`.

### Layer 2: The Holodeck Execution & Simulation Engine (`pkgs/holodeck`)
- **Process Sandboxing (`holodeck::sandbox::run_sandbox`)**:
  - Executes commands inside `bwrap` with `--unshare-all`, `--die-with-parent`, `--new-session`, `--clearenv`, read-only `/nix/store` and system paths, isolated `--tmpfs /tmp` and `--tmpfs /run`, and fails closed if namespace creation or guest execution fails.
- **Ephemeral Git Worktree (`holodeck::worktree::EphemeralWorktree`)**:
  - Provisions throwaway detached worktrees (`git worktree add --detach`), captures unified diffs including untracked files (`git add -N . && git diff HEAD --binary --no-color`), and guarantees teardown via explicit `cleanup()` and RAII `Drop` (`git worktree remove --force` + `git worktree prune`).
- **Live Environment Synthesis (`holodeck::synth::run_synthesized_sandbox`)**:
  - Validates Nixpkgs attribute identifiers against injection and reserved keywords, synthesizes a declarative `shell.nix`, resolves store binary paths without leaking personal `/home` directories, and verifies the environment inside `run_sandbox` (failing closed on error).
- **Headless MicroVM Verification (`holodeck::simulation::simulate_vm`)**:
  - Builds `.#nixosConfigurations.<target>.config.system.build.vm`, boots QEMU headlessly (`-nographic -no-reboot`), and verifies systemd boot milestones over serial stdout.

### Layer 3: The Sensor Array MCP Daemon (`pkgs/sensor-array`)
- **Transports (`src/mcp/transport.rs`)**:
  - Supports `--stdio` and Unix domain socket `/run/user/$UID/sensor-array.sock` (`0600` permissions, `64 KiB` line bound, 32-connection `Semaphore`).
- **18 Registered MCP Tools (`src/tools/mod.rs`)**:
  - **Systemd (`zbus` `org.freedesktop.systemd1`)**: `systemd_list_units`, `systemd_get_unit_status`, `systemd_restart_unit` (guarded by `is_unit_allowed_for_restart`), `systemd_get_unit_logs`.
  - **Network (`zbus` `org.freedesktop.NetworkManager`)**: `network_get_status`, `network_scan_wifi`.
  - **Power (`zbus` `org.freedesktop.UPower`)**: `power_get_status`.
  - **Audio & Media (`wpctl` + `zbus` MPRIS2)**: `audio_get_status`, `audio_set_volume`, `media_control`.
  - **Hyprland Compositor (`.socket.sock`)**: `hyprland_get_workspaces`, `hyprland_get_windows`, `hyprland_dispatch` (strictly allowlisted commands and binaries).
  - **Holodeck (In-Process Rust Integration)**: `holodeck_exec`, `holodeck_synthesize`, `holodeck_test_vm`.
  - **Universal Memory (`timeline.db`)**: `timeline_query`, `timeline_record_event`.
- **Proactive "Yellow Alert" Watcher (`src/watcher.rs`)**:
  - Polls `System` and `User` systemd scopes every 15 seconds, fetches per-unit journal logs (`process_unit_snapshot_with_log_map`) for newly failed units, synthesizes root-cause hypotheses (`OOM`, `EADDRINUSE`, `EACCES`, `ENOENT`), and records failure/recovery events into `timeline.db`.

### Layer 4: Ambient Symbiosis — HUD & Agent Bridge (`pkgs/agent-bridge`, `shell.qml`)
- **Wayland Layer-Shell HUD (`home/modules/desktop/hud/shell.qml`)**:
  - Quickshell overlay anchored to `WlrLayer.Top`, rendering Subspace Violet (`#a371f7`) thoughts, live MCP tool badges, Yellow Alert banners, side-by-side Diff Inspector cards, and confirmation/undo controls.
- **Dual-Engine Orchestrator (`src/planner.rs`)**:
  - Streams multi-turn tool-calling completions from Ollama (`/api/chat`) or OpenAI (`/v1/chat/completions`), falling back to a deterministic heuristic router when offline.
- **Transactional Proposal Store, Session Memory & Time-Travel Ledger (`src/proposal.rs`, `src/session.rs`)**:
  - Persists multi-turn conversational session state (`~/.local/state/isolinear/session.json`), staged proposals (`~/.local/state/isolinear/proposals/`), and an immutable LIFO execution ledger (`~/.local/state/isolinear/proposals/ledger/`) across reboots/upgrades, enabling atomic rollback (`isolinear-agent undo` or *"Computer, undo that"*) across Git patches, NixOS modules, and synthesized `shell.nix` files.

### Layer 5: Universal Memory & Audit Trail (`pkgs/sensor-array/src/timeline/`)
- **SQLite WAL + FTS5 + Semantic Intent Expansion (`src/timeline/mod.rs`, `src/timeline/semantic.rs`)**:
  - Stores structured telemetry in `~/.local/share/isolinear/timeline.db` with Porter-stemmed FTS5 indexing, BM25 ranking, 18-cluster synonym expansion (`TIMELINE_SYNONYM_GROUPS`), shell `PROMPT_COMMAND` failure hooks, and automatic 10,000-row pruning.

---

## 3. Remediated Audit Findings (`v0.5.5`)

1. **Holodeck Fail-Closed Sandbox Enforcement (`pkgs/holodeck/src/synth.rs`, `pkgs/holodeck/src/sandbox.rs`)**:
   - Removed `run_clean_env_fallback` in `synth.rs` and the `--share-net` fallback in `sandbox.rs` so guest errors (`Operation not permitted`) or restricted namespaces never trigger unsandboxed host execution or unintended host network sharing. Preserved via regression test `test_synth_cli_fails_closed_on_eperm_and_never_runs_unsandboxed_on_host`.
2. **Dynamic Service & Diff Extraction in Planner and Proposal Engine (`pkgs/agent-bridge/src/planner.rs`, `pkgs/agent-bridge/src/proposal.rs`)**:
   - Replaced hardcoded `ollama.nix` / `Gen 42` / `(+2, -2 lines)` assumptions with dynamic extraction of the requested service/module path (`extract_requested_service_from_prompt`, `extract_nix_module_rel_path`, `extract_nix_service_name`) and real diff line statistics (`count_diff_line_stats`).
3. **Impermanence & Workspace Allowlist Alignment (`modules/core/impermanence.nix`)**:
   - Added `git`, `projects`, `dev`, and `code` to `environment.persistence."/persist".users.${userName}.directories` so all six workspace directories allowlisted by `isolinear-core` survive reboots.
4. **Bare-Metal vs. VM Kernel/DRM Separation & Disko Wiring (`modules/core/default.nix`, `modules/desktop/default.nix`, `flake.nix`)**:
   - Scoped `initcall_blacklist=simpledrm_platform_driver_init` and `AQ_NO_MODIFIERS = "1"` exclusively to `specialisation.vm` and `nixosConfigurations.vm`, and wired `config.isolinear.storage.{targetDisk,luksMapperName}` into `disko.nix`.
5. **Per-Unit Yellow Alert Log Isolation & System-Scope Telemetry (`pkgs/sensor-array/src/watcher.rs`, `pkgs/agent-bridge/src/telemetry.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
   - Added `process_unit_snapshot_with_log_map` so simultaneous unit failures record their own distinct journal logs, and updated HUD telemetry/triage to query both `user` and `system` systemd scopes.
