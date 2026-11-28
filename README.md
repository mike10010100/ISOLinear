# ISOLinear 🛸

> **The Agent-Native, Declarative, Immutable Operating System.**  
> *Star Trek computing built on NixOS, hermetic sandboxes, and modern Wayland primitives.*

---

[![NixOS](https://img.shields.io/badge/NixOS-Unstable-blue.svg?logo=nixos&logoColor=white)](https://nixos.org)
[![Compositor](https://img.shields.io/badge/Compositor-Hyprland-brightgreen.svg?logo=wayland&logoColor=white)](https://hyprland.org)
[![Protocol](https://img.shields.io/badge/Agent_Protocol-MCP-orange.svg)](https://modelcontextprotocol.io)
[![License](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

---

## What is ISOLinear?

Most "developer-focused" Linux spins are essentially collections of bash scripts and dotfiles placed over mutable distributions. While visually appealing, they break down in the era of autonomous AI agents: giving generative models mutable root access guarantees eventual system degradation and broken states.

**ISOLinear** is an architectural reimagining of the developer operating system:
* **The System is a Pure Function**: Configured 100% declaratively via Nix flakes. An ephemeral root filesystem (a Btrfs subvolume wiped and recreated at every boot) erases all state on reboot.
* **The Holodeck (Hermetic Sandboxing)**: Agents operate in isolated, zero-privilege containers (`bwrap` / `podman`) and MicroVM simulations (`nixos-rebuild build-vm`). The agent never touches your host system unverified.
* **The Sensor Array (Structured Telemetry via MCP)**: Instead of scraping noisy terminal text streams, the agent interacts with Linux subsystems (D-Bus, `systemd`, `NetworkManager`, `PipeWire`, Hyprland) via structured Model Context Protocol (MCP) APIs.
* **Ambient Interface**: A low-latency, high-contrast Wayland HUD overlay (invoked via `SUPER + Space` or push-to-talk voice capture `SUPER + C`).

### The Quadruple Resonance (Triple Entendre + 24th-Century Heritage)
1. **`.iso`**: Bootable, bit-reproducible installation media generated directly from the Nix flake.
2. **Isolation**: Zero-trust ephemeral sandboxes preventing host contamination.
3. **Linearity**: The immutable, strictly versioned generational timeline with instantaneous rollback.
4. *(Heritage)*: A tribute to the optical **Isolinear chips** of 24th-century Federation computing.

---

## Architecture

```
┌────────────────────────────────────────────────────────────────────────┐
│                   Ambient HUD / Compositor Layer                       │
│   (Hyprland Wayland IPC + Quickshell Ambient HUD + Push-to-Talk Voice) │
├────────────────────────────────────────────────────────────────────────┤
│                     Agent Core & Context Engine                        │
│        (Local/Remote LLM Orchestrator + Local SQLite FTS5 Store)       │
├────────────────────────────────────────────────────────────────────────┤
│                 The Sensor Array (OS Telemetry via MCP)                │
│    (Structured JSON-RPC over D-Bus, systemd, PipeWire, NetworkManager) │
├────────────────────────────────────────────────────────────────────────┤
│                The Holodeck Engine (Blast Radius Control)              │
│       (Ephemeral MicroVMs, bubblewrap sandboxes, nix develop shells)   │
├────────────────────────────────────────────────────────────────────────┤
│                  Immutable Core (NixOS Flake Base)                     │
│      (Erase-your-darlings ephemeral root, /nix store, Disko, Btrfs)    │
└────────────────────────────────────────────────────────────────────────┘
```

---

## Documentation

* 🛸 **[First-Principles Vision & Architecture (`VISION.md`)](./VISION.md)** — Bottom-up examination of the "Star Trek Computer" paradigm, foundational axioms, 5-layer anatomy, and transactional interaction loops.
* 📖 **[Product Requirements Document (`PRD.md`)](./PRD.md)** — Comprehensive architecture, subsystem breakdowns, user scenarios, and technical roadmap.
* 🦀 **[Rust Best Practices Blueprint](https://github.com/mike10010100/rust-best-practices)** — Production-grade stability design patterns, defensive async architecture, and zero-panic resilience standards enforced across all Rust daemon components.

---

## Repository Structure

```
ISOLinear/
├── flake.nix             # Flake entrypoint: workstation + iso + disko config
├── flake.lock            # Pinned dependency hashes
├── disko.nix             # Declarative disk layout (LUKS2 + Btrfs + ephemeral root)
├── .envrc                # direnv + nix-direnv dev shell
├── hosts/
│   ├── iso/              # Bootable installer ISO definition
│   └── workstation/      # Primary target hardware configuration
├── modules/
│   ├── core/             # Base NixOS system (boot, kernel, nix, users)
│   │   └── impermanence.nix   # Erase-your-darlings ephemeral root wipe
│   ├── desktop/          # (Phase 2) Hyprland, Wayland protocols, audio, fonts
│   ├── sensor-array/     # (Phase 3) D-Bus & systemd MCP daemon
│   └── holodeck/         # (Phase 4) Bubblewrap & MicroVM sandboxing runners
├── home/                 # Home-Manager configurations (shell, git, ...)
├── pkgs/                 # Custom packages and overlays
├── VISION.md             # First-Principles Vision & "Star Trek Computer" Architecture
└── PRD.md                # Product Requirements Document
```

### Quickstart

```sh
# Enter the dev shell (requires direnv, or run `nix develop`)
direnv allow

# Evaluate both systems
nix flake check --no-build
nix eval .#nixosConfigurations.workstation.config.system.build.toplevel.drvPath

# Build the bootable installer ISO
nix build .#iso          # -> result/iso/*.iso

# Partition, format and mount a target disk declaratively.
# `--argstr disk` overrides the device (default: /dev/nvme0n1).
# `--argstr passwordFile` optionally supplies a passphrase file for automated /
# non-interactive installs (default: null, prompts interactively).
# Note the pinned disko rev must match flake.lock to avoid version skew. Use
# --argstr (not --arg): disko options require strings.
nix run "github:nix-community/disko/725ea35e410ad83be4931d1bff7e090eacaf3563" -- \
  --mode destroy,format,mount --flake .#workstation --argstr disk /dev/nvme0n1

# Provision the operator password hash on the freshly mounted /persist
mkdir -p /mnt/persist/secrets && chmod 700 /mnt/persist/secrets
nix shell nixpkgs#mkpasswd -c mkpasswd > /mnt/persist/secrets/iso-password.hash

# Install onto the mounted target (bare metal / NVMe):
nixos-install --flake .#workstation --no-root-passwd

# Alternatively, for virtual machines (QEMU / KVM with virtio /dev/vda):
# nixos-install --flake .#vm --no-root-passwd
```

> **VM Display & Boot Notes**:
> - **LUKS Password Prompt**: On boot, the disk encryption prompt (`cryptroot`) is directed to the primary graphical console (`tty0`) as well as the serial console (`ttyS0`). Enter your passphrase (default for demo/test installs: `isolinear`).
> - **VirtIO-GPU & Wayland**: In virtualized environments (QEMU, KVM, virt-manager, Proxmox), `simpledrm` is blacklisted so `virtio_gpu` claims `/dev/dri/card0`, and `AQ_NO_MODIFIERS=1` is exported to prevent buffer allocation crashes under Hyprland / Aquamarine.


### The Sensor Array (MCP Telemetry Daemon)

Agents (Claude, Cursor, Antigravity) connect to the local telemetry daemon via standard input/output or the ambient user Unix domain socket:

```sh
# Method 1: Direct stdio invocation (for subprocess MCP clients)
sensor-array --stdio

# Method 2: Ambient session socket (persisted under user runtime dir)
nc -U /run/user/$UID/sensor-array.sock
```

#### Exposed MCP Tools:
* `systemd_list_units`: Query loaded/active system and user units.
* `systemd_get_unit_status`: Inspect unit load, active state, sub-state, and enablement.
* `systemd_restart_unit`: Restart user or system service units.
* `systemd_get_unit_logs`: Retrieve recent journal logs for a designated unit with line bounds and input sanitization.
* `network_get_status`: `NetworkManager` connectivity, active connection, interfaces, IPv4 addresses, and active VPN tunnels.
* `network_scan_wifi`: Scan wireless access points, SSIDs, signal strengths, frequencies, and encryption suites.
* `power_get_status`: `UPower` battery level, charging status, and AC connection.
* `audio_get_status`: Query PipeWire default sink volume, mute state, and active MPRIS media players.
* `audio_set_volume`: Adjust PipeWire default sink volume or mute state via `wpctl`.
* `media_control`: Control MPRIS media player playback (`play_pause`, `play`, `pause`, `next`, `previous`, `stop`).
* `hyprland_get_workspaces`: Wayland active workspaces, monitor assignments, and window counts.
* `hyprland_get_windows`: Open application windows, window titles, classes, and positions.
* `hyprland_dispatch`: Dispatch compositor actions (`workspace <N>`, `exec <app>`, `close`, Lua dispatches).
* `holodeck_exec`: Execute an ephemeral, sandboxed command via Bubblewrap with scrubbed environment and zero-trust host isolation.
* `holodeck_synthesize`: Synthesize a declarative Nix environment (`shell.nix`) for requested packages and execute inside an ephemeral Bubblewrap (`bwrap`) container without polluting the host.
* `holodeck_test_vm`: Simulate and validate a NixOS system configuration inside a headless MicroVM before applying changes to the host.
* `timeline_query`: Query the Universal Memory (`timeline.db`) event store using FTS5 BM25 ranking and semantic intent expansion.
* `timeline_record_event`: Append structured audit events, user prompts, or milestones into Universal Memory.

### The Holodeck (Agent Execution Engine)

The Holodeck provides deterministic blast radius control for autonomous agents, ensuring zero host pollution or credential leakage:

```sh
# 1. Ephemeral Sandboxed Command (unshared user/IPC/PID/UTS/cgroup/network namespaces)
holodeck run -- echo "Hello from isolated sandbox"

# 2. Ephemeral Sandbox with Persistent Workspace & Outbound Network
holodeck run --workspace ~/git/my-project --network -- cargo test

# 3. Structured JSON Telemetry Output (for agent orchestrators)
holodeck run --json -- ls -la /

# 4. MicroVM System Configuration Validation
# Builds and boots the NixOS configuration inside headless QEMU to verify systemd boot targets:
holodeck test-vm --flake .#vm --timeout 60 --json
```

### The Ambient HUD (Quickshell Interface)

The Ambient HUD is a Wayland Layer Shell overlay built with Quickshell (Qt6/QML) and `isolinear-agent`:

* **Global Keybinding**: `SUPER + Space` toggles the HUD overlay instantly with zero startup latency via Quickshell IPC.
* **Push-to-Talk Voice Pipeline**: `SUPER + C` ("Computer") triggers native PipeWire audio capture and local speech transcription (`whisper-cli`).
* **Live Telemetry & Thought Streaming**: Visualizes real-time Subspace Violet (`#a371f7`) reasoning chains, live MCP tool call execution telemetry, and structured markdown cards.
* **CLI Interactivity**:
  ```sh
  # Toggle or submit directly via IPC
  quickshell ipc call hud toggle
  quickshell ipc call hud submit "Inspect network status"

  # Direct CLI orchestration & telemetry
  isolinear-agent telemetry
  isolinear-agent llm-status
  isolinear-agent run --prompt "Show failed systemd units and logs"
  isolinear-agent run --api-url http://127.0.0.1:11434 --model qwen2.5-coder:latest --prompt "Inspect network status"
  ```

### Universal Memory & Audit Trail (Layer 5)

ISOLinear features a local, durable, structured SQLite event log (`timeline.db`) managed by `sensor-array` with WAL mode and zero ambient cloud telemetry:

* **Automatic Tool Auditing**: Discrete mutating and execution actions across systemd restarts, audio/media controls, Hyprland dispatches, and Holodeck sandboxes are automatically recorded with duration in milliseconds, arguments, exit statuses, and diagnostic excerpts (bounded to 10,000 rows; high-frequency read-only telemetry polls are excluded to preserve signal quality).
* **Retrospective Contextual Recall**: Query past events and diagnostic failures naturally without copy-pasting logs:
  - *"Why did my build fail?"*
  - *"Show recent failures from the last 20 minutes"*
  - *"Show Universal Memory audit timeline"*
* **CLI Inspection**:
  ```sh
  # View recent timeline events
  isolinear-agent timeline

  # Query only failure events within the past 30 minutes (1800s)
  isolinear-agent timeline --only-errors --since 1800

  # Search event logs for holodeck or sandbox sessions
  isolinear-agent timeline --search holodeck
  ```
* **Durable Storage**: Located at `/persist/var/lib/isolinear/timeline.db` on NixOS (persisted across ephemeral reboots via Btrfs impermanence), falling back to `~/.local/share/isolinear/timeline.db` on non-NixOS hosts.

---

## License

MIT © 2026 ISOLinear Contributors.

