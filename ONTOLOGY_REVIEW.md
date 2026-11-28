# Bottom-Up Ontological Review: ISOLinear (`v0.5.8`)

**Date**: 2026-12-04  
**Scope**: Full-stack, ground-truth ontological, architectural, and empirical (`real-testing`) review of the `ISOLinear` repository across Layer 0 (`isolinear-core`), Layer 1 (NixOS Flake, Disko, Impermanence, Home-Manager), Layer 2 (`holodeck`), Layer 3 (`sensor-array`), Layer 4 (`agent-bridge` + Quickshell HUD), and Layer 5 (`timeline.db` Universal Memory).

---

## 1. First Principles & Teleological Foundation

### 1.1 The Problem: Collapse of the 1970s Teletype Assumption
Traditional POSIX operating systems assume a human operator typing imperative commands into a stateful root filesystem and reading unstructured ASCII byte streams (`stdout`/`stderr`). Under autonomous AI agents, this model fails in three ways:
1. **Unbounded Blast Radius**: Imperative package/file mutations (`rm`, `chmod`, `pip`, `systemctl`) execute directly on the host with ambient access to personal credentials (`~/.ssh`, `~/.gnupg`).
2. **Brittle Text Scraping**: Agents are forced to parse human CLI output instead of querying typed system schemas.
3. **Siloed Terminal UX & Opaque State**: AI interaction is trapped in terminal windows without Wayland compositor awareness, persistent event audit memory, or transactional rollback.

### 1.2 The Goal: The Agent-Native "Star Trek Ship's Computer" OS
ISOLinear organizes the workstation into six grounded layers built on four architectural axioms:
- **Axiom I (Pure-Functional Host — Layer 1)**: Declarative NixOS Flake backed by Disko GPT/LUKS2/Btrfs and Stage-1 systemd initrd ephemeral root resets (`erase-root.service`).
- **Axiom II (Speculative Quarantine — Layer 2)**: Untrusted code, synthesized package shells, and OS simulation runs execute inside rootless Bubblewrap (`bwrap --unshare-all --clearenv`) containers, detached Git worktrees (`EphemeralWorktree`), or headless QEMU MicroVMs (`holodeck test-vm`).
- **Axiom III (Typed Telemetry Bus — Layer 3)**: 18 Model Context Protocol (MCP) JSON-RPC 2.0 tools backed primarily by `zbus` 6.2 D-Bus proxies, Wayland/Hyprland IPC sockets, and direct in-process `holodeck` library calls (with `wpctl` and `journalctl` CLI integrations noted transparently in §3).
- **Axiom IV (Ambient Symbiosis & Omniscient Memory — Layers 4 & 5)**: Wayland Layer-Shell HUD (`SUPER + Space`), push-to-talk voice (`SUPER + C`), approval-gated proposals (*"Computer, engage"*), a durable LIFO Time-Travel Execution Ledger (*"Computer, undo that"*), and local SQLite WAL + FTS5 audit memory (`timeline.db`).

---

## 2. Bottom-Up Ground-Truth Taxonomy (Layer 0 → Layer 5)

### Layer 0: Foundational Primitives ([`pkgs/isolinear-core`](pkgs/isolinear-core/src/lib.rs))
- **Safety Gates**: `#![forbid(unsafe_code)]`, `#![deny(clippy::all, clippy::pedantic, clippy::nursery, clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
- **Entities**:
  - `IsolinearError` (`thiserror` domain error preserving `std::io::Error` and `serde_json::Error` via `#[from]`).
  - `ProfileConfig` (aliased as `SandboxProfile`) and `SandboxProfilesConfig`: shared sandbox profile schema supporting `camelCase` (`/etc/holodeck/profiles.json`) and `snake_case` JSON.
  - `validate_workspace_path`: component-by-component path resolver enforcing `MAX_SYMLINK_HOPS = 40`, blocking forbidden system roots (`/`, `/root`, `/boot`, `/etc`, `/sys`, `/proc`, `/dev`, `/run`, `/persist`, `/nix`), rejecting hidden/credential components (`.ssh`, `.gnupg`, `.aws`, `secrets`, non-`.tmp*` dotfiles), and restricting workspaces to `/tmp`, `/var/tmp`, `/build`, `$HOME/{workspace,src,git,projects,dev,code}`, or `/home/iso/{workspace,src,git,projects,dev,code}`.

### Layer 1: Pure-Functional OS Substrate ([`flake.nix`](flake.nix), [`disko.nix`](disko.nix), `modules/`, `hosts/`, `home/`)
- **Storage & Impermanence**: GPT + `2G` vfat ESP (`/boot`) + LUKS2 (`cryptroot`) + Btrfs (`ISOLinear`) with subvolumes `/root` (ephemeral `/`), `/persist`, `/nix`, and `/swap` (`16G` swapfile). `boot.initrd.systemd.services.erase-root` archives `/root` to `/old_roots/<timestamp>`, prunes archives older than `retentionDays` (default `14`), and creates a clean `/root` subvolume before `sysroot.mount`.
- **Hardened Daemon & Persistence Policy**: `nix.settings.sandbox = true`, `trusted-users = [ "root" ]`, `allowed-users = [ "root" "@wheel" ]`. Initial password bootstrap writes only a SHA-512 hash to `/persist/secrets/${userName}-password.hash` (no plaintext password persisted on disk).
- **Unified Option Schema ([`modules/isolinear.nix`](modules/isolinear.nix))**: Exposes `options.isolinear.{enable, user, storage, services.{sensor-array, agent-bridge}, programs.holodeck}` and wires `config.isolinear.storage.{targetDisk, luksMapperName}` into `disko.nix`. `hosts/workstation/default.nix` configures all subsystems through `isolinear.*` and keeps `dev.allowedDirectories = [ ]` so host `/tmp` is never bind-mounted over sandbox `--tmpfs /tmp`.

### Layer 2: The Holodeck Execution & Simulation Engine ([`pkgs/holodeck`](pkgs/holodeck/src/lib.rs))
- **Bubblewrap Isolation (`sandbox.rs`)**: Invokes `bwrap` with `--unshare-all`, `--die-with-parent`, `--new-session`, `--clearenv`, and `--setenv` (host `cmd.env_clear()` keeps caller-supplied env vars strictly inside the guest namespace). `validate_env_key` blocks all `LD_*` keys plus `GCONV_PATH`, `GLIBC_TUNABLES`, `HOSTALIASES`, `LOCPATH`, `MALLOC_TRACE`, `BASH_ENV`, `ENV`, `PROMPT_COMMAND`, and `IFS`. `validate_bind_mount` blocks bare `/tmp`/`/var/tmp` host sources and protected container mount targets (`/`, `/tmp`, `/run`, `/var`, `/etc`, `/proc`, `/dev`, `/nix`, `/nix/store`, `/usr`, `/bin`, `/lib`, `/lib64`).
- **Ephemeral Git Worktree (`worktree.rs`)**: `EphemeralWorktree` runs `git worktree add --detach` on the host, mounts the checkout at `/workspace` (without exposing host `.git` inside `bwrap`), captures diffs on the host via `git add -N . && git diff HEAD`, and enforces teardown via `cleanup()` and RAII `Drop` (`git worktree remove --force` + `git worktree prune`).
- **Environment Synthesis (`synth.rs`)**: Validates Nixpkgs identifiers against injection/reserved keywords, renders declarative `shell.nix`, resolves local hermetic `/nix/store/.../bin` paths (and invokes `nix build --no-link --print-out-paths nixpkgs#<pkg>` when `--network` is explicitly enabled), and verifies inside `bwrap` — failing closed (`exit 1`) if any requested package binary is missing.
- **Headless MicroVM Harness (`simulation.rs`)**: Validates local flake refs, builds `.#nixosConfigurations.<target>.config.system.build.vm`, and runs headless QEMU (`-nographic -serial stdio -monitor none -display none`) scanning serial console output for systemd boot milestones.

### Layer 3: The Sensor Array MCP Daemon ([`pkgs/sensor-array`](pkgs/sensor-array/src/lib.rs))
- **Transports (`mcp/transport.rs`)**: `--stdio` and Unix domain socket (`/run/user/$UID/sensor-array.sock`, `0600`, 32-connection semaphore, `MAX_MCP_LINE_BYTES = 1 MiB` bounded reader via `read_bounded_line`).
- **18 Registered MCP Tools (`tools/mod.rs`)**:
  - **Systemd (`zbus` `org.freedesktop.systemd1`)**: `systemd_list_units`, `systemd_get_unit_status`, `systemd_restart_unit` (guarded by `is_unit_allowed_for_restart`), `systemd_get_unit_logs`.
  - **Network (`zbus` `org.freedesktop.NetworkManager`)**: `network_get_status`, `network_scan_wifi`.
  - **Power (`zbus` `org.freedesktop.UPower`)**: `power_get_status`.
  - **Audio & Media (`wpctl` + `zbus` MPRIS2)**: `audio_get_status`, `audio_set_volume`, `media_control`.
  - **Hyprland IPC (`.socket.sock`)**: `hyprland_get_workspaces`, `hyprland_get_windows`, `hyprland_dispatch` (`exec` guarded by `is_allowed_hyprland_exec` desktop-launcher allowlist).
  - **Holodeck (In-Process Rust Library)**: `holodeck_exec`, `holodeck_synthesize`, `holodeck_test_vm`.
  - **Universal Memory (`timeline.db`)**: `timeline_query` (supports `event_types` array filter, FTS5 + BM25, semantic expansion), `timeline_record_event`.
- **Audit Separation**: Only discrete mutating/execution tools (`is_audit_worthy_tool`) are auto-recorded into `timeline.db`, with 8 KiB UTF-8 truncation; read-only telemetry polls do not pollute Universal Memory.
- **Yellow Alert Watcher (`watcher.rs`)**: In `--socket` mode, polls `System` and `User` systemd scopes every 15s, fetches per-unit logs (`process_unit_snapshot_with_log_map`), synthesizes root-cause hypotheses (`EADDRINUSE`, `EACCES`, `OOM`, `ENOENT`), and logs `service_failure` / `service_recovery` events.

### Layer 4: Ambient Symbiosis — HUD & Agent Bridge ([`pkgs/agent-bridge`](pkgs/agent-bridge/src/lib.rs), [`shell.qml`](home/modules/desktop/hud/shell.qml))
- **Wayland Layer-Shell HUD**: Quickshell provides `WlrLayer.Background` (grid backdrop), `WlrLayer.Top` (36px status bar with direct `isolinear-agent dispatch` workspace switching and pulsing Yellow Alert pill), and `WlrLayer.Overlay` (modal HUD with unified diff inspector, non-optimistic card apply/undo tracking, and card-targeted `[ ↺ UNDO ]`).
- **Dual-Engine Orchestrator (`llm.rs`, `planner.rs`)**: Supports streaming Ollama (`/api/chat`) and OpenAI-compatible (`/v1/chat/completions` with indexed SSE `tool_calls` accumulation and `tool_call_id` correlation), with deterministic heuristic routing fallback.
- **Persistent State & Time-Travel Undo (`session.rs`, `proposal.rs`)**: Persists `session.json`, staged `PendingProposal` JSON files, and LIFO `ExecutionLedgerEntry` records under `~/.local/state/isolinear/`, supporting atomic `git apply -R` and pre-apply file-snapshot rollbacks.
- **Push-to-Talk Voice (`voice.rs`)**: Hotkey toggle (`SUPER + C`) coordinating `pw-record` via PID lockfile (`SIGINT` graceful stop on both toggle and timeout) and offline `whisper-cli` transcription.

### Layer 5: Universal Memory ([`pkgs/sensor-array/src/timeline/`](pkgs/sensor-array/src/timeline/mod.rs))
- **Storage & Search**: Local SQLite (`rusqlite` bundled, WAL mode) resolving `/persist/var/lib/isolinear/timeline.db` first on NixOS (falling back to `~/.local/share/isolinear/timeline.db` then `/tmp/isolinear/timeline.db`). Indexes events in `timeline_events_fts` (`porter unicode61` + BM25) with 10 static domain intent expansion rules (`INTENT_RULES` in `semantic.rs`), bounded automatically to `MAX_TIMELINE_ROWS = 10_000` rows.

---

## 3. Honest Architectural Boundaries & Remaining Limitations

To maintain ontological truthfulness, the following boundaries are explicitly documented rather than glossed over:
1. **CLI Subprocesses in Layer 3**: `audio_get_status`/`audio_set_volume` invoke WirePlumber's `wpctl` CLI (falling back to MPRIS D-Bus), and `systemd_get_unit_logs` invokes `journalctl` first (falling back to `org.freedesktop.systemd1` D-Bus unit/service properties). Native PipeWire C/Rust bindings and `sd-journal` bindings are future work.
2. **Search & Encryption Model in Layer 5**: Universal Memory is SQLite FTS5 + BM25 + 10 keyword-expansion rules (not an embedding/vector database) and relies on Layer 1 LUKS2 full-disk encryption (not per-file SQLCipher).
3. **Voice Activation**: Push-to-talk hotkey (`SUPER + C`) via PipeWire + `whisper-cli`; there is no always-on acoustic wake-word listener.
4. **Power Telemetry Scope**: `power_get_status` reports `UPower` battery/AC/energy rate telemetry; kernel hwmon/thermal-zone sensors are not yet exposed.
5. **Hardware Validation**: NixOS configurations (`workstation`, `vm`, `iso`) are validated via `nix flake check` and QEMU/KVM virtualization; bare-metal hardware testing across diverse GPUs/NVMe controllers remains ongoing.
