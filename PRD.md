# ISOLinear: Product Requirements Document (PRD)

> **"Computer, run diagnostic on the primary subroutines."**  
> *An agent-native, declarative, immutable operating system engineered for autonomous human-AI collaboration.*

---

## 1. Executive Summary & Vision

> **See also**: [🛸 `VISION.md` — First-Principles Vision & "Star Trek Computer" Architecture](./VISION.md) for the bottom-up derivation of ISOLinear's four axioms, transactional proposal engine, and omniscient memory loops.

**ISOLinear** is an opinionated, immutable, and declarative Linux distribution designed from the ground up for the agentic computing era. While conventional modern "hacker distributions" (such as Omarchy or Omakub) are essentially curated sets of shell scripts and mutable dotfiles overlaid on traditional distributions, **ISOLinear** is an architectural rethink:

Operating systems were originally built around the assumption that human users manually execute shell commands and modify configuration files. In an era where autonomous AI agents research, build, test, and manipulate operating system environments, treating the OS as a mutable, stateful bag of files is fundamentally unsafe and brittle.

ISOLinear solves this by unifying **NixOS pure-functional immutability**, **hermetic sandboxing (The Holodeck)**, and **structured OS-level introspection (The Sensor Array)** into an ambient, keyboard- and voice-first interface.

### The Quadruple Resonance of ISOLinear (Triple Entendre + Federation Heritage)
1. **`.iso`**: Bootable, deterministic, bit-reproducible image generation (`nixos-generate -f iso`).
2. **Isolation**: Zero-trust, hermetically sealed sandboxes ("Holodecks") where AI agents generate and execute code without ever threatening host system integrity.
3. **Linearity**: The immutable, strictly ordered generational timeline of the system state (`Generation N -> Generation N+1`), providing instant, mathematically guaranteed rollbacks.
4. *(Heritage)*: A deliberate homage to the optical **Isolinear chips** that powered 24th-century Federation computing in *Star Trek: The Next Generation*.

---

## 2. Core Pillars & Architecture

```
┌────────────────────────────────────────────────────────────────────────┐
│                   Ambient HUD / Compositor Layer                       │
│      (Hyprland Wayland IPC + Quickshell Ambient HUD + Voice Wake)      │
├────────────────────────────────────────────────────────────────────────┤
│                     Agent Core & Context Engine                        │
│          (Local/Remote LLM Orchestrator + Local Event Vector/DB)       │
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

## 3. Subsystem Specifications

### 3.1. Layer 1: The Immutable Core (NixOS Foundation)
The base operating system is non-negotiably declarative and immutable.

* **Flake-Driven Architecture**: The entire machine configuration (kernel parameters, drivers, desktop compositor, default toolchains, network configurations) is defined in a hermetic `flake.nix`.
* **"Erase Your Darlings" (Stateless Root)**:
  * The root filesystem (`/`) is an ephemeral Btrfs subvolume, wiped and recreated on every boot (initrd-stage erase unit). This achieves the same outcome as a RAM-backed tmpfs root without its memory and disk-full hazards.
  * Only strictly designated directories (`/nix`, `/persist`, and whitelisted paths under `/home/<user>` such as workspaces, keys, and dotfiles) persist across reboots via declarative impermanence.
  * No stray files, zombie configurations, or rogue packages can survive a restart.
* **Instant Generational Rollbacks**:
  * Every system rebuild creates an immutable generation symlink.
  * If an update, driver, or agent modification fails, the system can instantly rollback (`nixos-rebuild switch --rollback`) or select any prior generation from the bootloader (systemd-boot / GRUB).
* **Declarative Storage with Disko**:
  * Disk partitioning, LUKS2 full-disk encryption, and Btrfs/ZFS subvolume layouts are specified as pure code in `disko.nix`.

### 3.2. Layer 2: The Holodeck Engine (Execution Sandboxing)
An agent must never run unverified, generative code directly against the host user session. All agent-driven development happens in a Holodeck.

* **Ephemeral Workspaces**:
  * When an agent is tasked with building or testing software, it provisions a throwaway Git worktree coupled with a sandboxed environment (`bwrap` / `bubblewrap` or `podman`).
  * The sandbox has read-only access to host system libraries via the Nix store, but zero access to personal credentials, SSH keys, browser cookies, or home directories unless explicitly granted.
* **MicroVM Simulations (`nixos-rebuild build-vm`)**:
  * For operating system modifications, driver changes, or service adjustments, the agent synthesizes a lightweight QEMU MicroVM of the proposed system state.
  * The agent tests its modifications inside the simulation, validates that services reach healthy state, captures telemetry/screenshots, and presents the verified diff to the human for approval.
* **Zero-Pollution Toolchain Resolution**:
  * On-demand tools are executed via `nix run nixpkgs#<tool>` or within transient `nix shell` environments. The host system remains pristine.

### 3.3. Layer 3: The Sensor Array (OS Telemetry & MCP Daemon)
Unix traditionally treats inter-process communication as unstructured text streams (`stdout`/`stderr`), forcing agents to parse brittle CLI outputs (e.g., `grep` on `ps aux` or `nmcli`). ISOLinear replaces this with structured APIs.

* **The Sensor Daemon**:
  * A lightweight local daemon written in pure safe Rust connecting to the Linux **D-Bus** message bus and **systemd** APIs.
  * Adheres strictly to the [Rust Best Practices Blueprint](https://github.com/mike10010100/rust-best-practices) (`#![forbid(unsafe_code)]`, zero-panic runtime paths, defensive async concurrency with lock-guard drops before `.await`, clock-warp safety, and typed `thiserror` domain errors).
  * Exposes an MCP (Model Context Protocol) server over standard input/output or Unix domain sockets.
* **Exposed Telemetry & Control Surfaces**:
  * **Network**: Real-time Wi-Fi scanning, connection strength, VPN status via `org.freedesktop.NetworkManager`.
  * **Power & Thermal**: Battery discharge rate, thermal throttling, AC state via `org.freedesktop.UPower`.
  * **Audio & Media**: Input/output device routing, active stream volumes, MPRIS playback controls via PipeWire.
  * **System Services**: Unit states, failure logs, real-time journal streaming via `systemd` DBus.
  * **Window State**: Active workspaces, focused window titles, geometry via Hyprland IPC.

### 3.4. Layer 4: The Interface & Ambient HUD
ISOLinear rejects the clunky 1980s neon-orange LCARS pastiche in favor of a sleek, ultra-modern, high-contrast visual language that feels diegetic to high-performance sci-fi while maintaining absolute developer ergonomics.

* **Compositor**: [Hyprland](https://hyprland.org/) (Wayland), chosen for its dynamic tiling, Wayland-native security, smooth animations, and comprehensive JSON IPC socket (`hyprctl -j`).
* **The Ambient HUD**:
  * Triggered via global keybinding (`SUPER + Space`) or push-to-talk voice capture (`SUPER + C`).
  * Built using **Quickshell** (Qt/QML) or lightweight Wayland Layer Shell overlay.
  * Displays a non-intrusive modal overlay with:
    * Natural language prompt input.
    * Real-time streaming agent thought processes and tool calls.
    * Visual artifacts (formatted markdown, diff inspectors, confirmation cards).
* **Agentic Workspace Orchestration**:
  * The agent can programmatically interact with `hyprctl` to organize user workspaces:
    * E.g., *"Set up my full-stack debugging environment"* -> creates a dedicated workspace, opens Neovim with the relevant project, splits a terminal with live server logs, and tiles a browser window pointed at `localhost:3000`.

### 3.5. Layer 5: Universal Memory & Audit Trail
* **Local Event Store**: A local SQLite WAL + FTS5 + BM25 database (protected at rest by Layer 1 LUKS2 full-disk encryption, bounded to 10,000 rows) logging auditable MCP actions, background systemd failures, failed shell commands, and transactional rollbacks.
* **Contextual Recall**: When the user asks, *"Why did my build fail 20 minutes ago?"*, the agent queries the local timeline using Porter stemming and domain intent expansion without needing the user to copy-paste terminal logs.
* **Privacy-First**: No system telemetry, user logs, or workspace context ever leaves the machine without explicit human consent.

---

## 4. User Experience & Workflows

### Scenario A: System Modification via Simulation
1. **User**: *"Computer, enable local Ollama LLM service with ROCm acceleration."*
2. **Agent**:
   * Evaluates `modules/services/ollama.nix`.
   * Proposes the declarative Nix module configuration.
   * Runs `nixos-rebuild build-vm` to verify that Ollama boots cleanly without dependency errors.
   * Emits a UI card in the HUD:
     ```
     [Proposed Change: +services.ollama.enable, +services.ollama.acceleration = "rocm"]
     [Simulation Status: PASSED (Booted in 3.4s, Port 11434 responding)]
     [Button: Apply to Bare Metal (Gen 42)] [Button: Discard]
     ```
3. **User** clicks `Apply` (or presses Enter). The system switches generation live with zero downtime.

### Scenario B: Zero-Pollution Disposable Dev Workspace
1. **User**: *"Computer, pull down this PR on GitHub, compile the C++ binary, and see why the tests fail."*
2. **Agent**:
   * Creates an ephemeral `bwrap` container with an isolated git worktree.
   * Derives a temporary `flake.nix` with `cmake`, `clang`, and dependencies.
   * Runs the test suite inside the sandbox.
   * Isolates the failing test, identifies a memory leak, generates a patch, and displays the side-by-side diff in the HUD.
   * The host system remains 100% untouched.

---

## 5. Technical Stack

| Component | Technology | Rationale |
| :--- | :--- | :--- |
| **Base Distribution** | **NixOS** (Unstable / Stable Channels) | Declarative, pure-functional, atomic generational rollbacks. |
| **Partitioning & FS** | **Disko + Btrfs on LUKS2** | Declarative disks, ephemeral root subvolume, transparent compression. (ZFS was rejected: ZFS-on-LUKS2 is redundant and ZFS would pin the kernel to 6.18 while nixpkgs-unstable is on 7.2.) |
| **Compositor** | **Hyprland (Wayland)** | High performance, JSON-RPC socket (`hyprctl -j`), modern Wayland protocols. |
| **User Space & Dotfiles** | **Home-Manager** | Declarative configuration of user environment, shell, and keybindings. |
| **OS Telemetry Daemon** | **Rust (`zbus` + MCP)** | Low memory footprint, safe async D-Bus/systemd integration, standard MCP. Adheres to [Rust Best Practices](https://github.com/mike10010100/rust-best-practices). |
| **Desktop HUD** | **Quickshell (QML) / Wayland Layer Shell** | Native GPU-accelerated rendering, ultra-low latency, modern reactive UI. |
| **Sandboxing** | **Bubblewrap (`bwrap`) + MicroVM** | Zero-privilege host isolation without Docker daemon overhead. |
| **Voice / Speech (Optional)** | **Whisper.cpp / Sherpa-onnx** | 100% local, low-latency, private offline speech-to-text. |

---

## 6. Project Roadmap

### Phase 1: Foundation (The Core Flake)
- [x] Initialize repository structure with Nix Flakes, Disko, and Home-Manager.
- [x] Implement declarative base configuration for x86_64 hardware.
- [x] Configure `disko` profile for encrypted Btrfs with ephemeral root.
- [x] Produce automated bootable ISO (`nix build .#nixosConfigurations.iso.config.system.build.isoImage`).

### Phase 2: Compositor & Aesthetics (The Canvas)
- [x] Package and configure Hyprland via Home-Manager with custom keybindings.
- [x] Develop the custom high-contrast, modern sci-fi color palette and typography (JetBrains Mono / Inter).
- [x] Implement basic window management rules and automated workspace layouts.
  > *Status: Fully implemented and verified on target QEMU VM (UEFI OVMF, virtio-gpu, encrypted Btrfs with Disko) with UWSM session management, tuigreet console DM, Mako notifications, and Kitty dynamic tiling; bare-metal hardware validation pending.*

### Phase 3: The Sensor Array (MCP Telemetry Daemon)
- [x] Build the standalone Rust daemon (`sensor-array`) interfacing with D-Bus (`zbus`) and Hyprland IPC.
- [x] Implement MCP tools for systemd services (units, status, restart, journal failure logs), UPower (battery, power, AC), and NetworkManager (IPs, gateways, Wi-Fi scanning, VPNs).
- [x] Implement PipeWire audio volume and MPRIS media player telemetry & playback control tools.
- [x] Expose Hyprland window/workspace management and dispatches over MCP.
  > *Status: Fully implemented and verified on target QEMU VM across 15 MCP tools. Adheres strictly to the Rust Best Practices Blueprint (`#![forbid(unsafe_code)]`, zero panics, strict clippy/nursery gates, saturating time math, cancellation tokens). Verified via both Unix domain socket (`/run/user/1000/sensor-array.sock`) and standard I/O (stdio) MCP JSON-RPC 2.0 streaming.*

### Phase 4: The Holodeck (Agent Execution Engine)
- [x] Script the ephemeral sandbox runner using `bwrap` and transient Nix shells.
- [x] Implement the `build-vm` validation workflow for system configuration proposals.
  > *Status: Fully implemented and verified on target QEMU VM. Written in pure safe Rust adhering to the [Rust Best Practices](https://github.com/mike10010100/rust-best-practices) (`#![forbid(unsafe_code)]`, zero panics, `-D warnings`). Provides hermetic Bubblewrap filesystem isolation (`holodeck run`), unshared PID/IPC/UTS/Cgroup/Net namespaces, ephemeral tmpfs scratch mounts, automated headless MicroVM booting (`holodeck test-vm`), and integration into `sensor-array` as MCP tools (`holodeck_exec`, `holodeck_test_vm`).*

### Phase 5: The Ambient HUD (Quickshell Interface)
- [x] Design and implement the Quickshell HUD overlay.
- [x] Implement the `agent-bridge` (`isolinear-agent`) MCP routing engine with streaming NDJSON event protocol (`thought`, `tool_call`, `tool_result`, `token`, `done`, `error`).
- [x] Integrate push-to-talk voice capture pipeline (`SUPER + C` / `isolinear-agent voice`) via PipeWire and local speech engines (`whisper-cli`).
- [x] Connect HUD to local/remote streaming LLM inference backend (Ollama NDJSON & OpenAI SSE streaming with multi-turn autonomous tool calling and graceful heuristic fallback).
  > *Status: Fully implemented and verified on target QEMU VM. Built using Quickshell (Qt6/Wayland Layer Shell) with resident systemd user daemon, diegetic abyssal void/isolinear cyan visual styling, real-time Subspace Violet thought streaming, live MCP tool call execution telemetry, PipeWire push-to-talk speech pipeline (`SUPER + C`), and an asynchronous streaming LLM client in `agent-bridge` supporting local Ollama (`/api/chat`) and OpenAI endpoints (`/v1/chat/completions`) with multi-turn autonomous tool execution over MCP and automatic fallback to the deterministic heuristic engine.*

### Phase 6: Universal Memory & Audit Trail (Layer 5)
- [x] Integrate structured, local SQLite database (`timeline.db`) with WAL mode in `sensor-array`.
- [x] Automatically capture all tool executions across systemd, NetworkManager, UPower, PipeWire, Hyprland, and Holodeck with execution latency, status, input arguments, and error outputs.
- [x] Expose `timeline_query` and `timeline_record_event` tools over the Model Context Protocol (MCP).
- [x] Implement retrospective intent routing in `agent-bridge` for queries like *"Why did my build fail?"*, *"Show recent failures"*, and relative time windows.
- [x] Expose `isolinear-agent timeline` CLI inspection utility.
- [x] Embed quick-access chips directly in the Ambient HUD.
  > *Status: Fully implemented and verified on target QEMU VM. Written in pure safe Rust adhering strictly to the [Rust Best Practices](https://github.com/mike10010100/rust-best-practices) (`#![forbid(unsafe_code)]`, zero unwrap/expect in non-test code, clippy pedantic & nursery gates). Stored durably at `~/.local/share/isolinear/timeline.db` with Btrfs impermanence bind-mount preservation across ephemeral boots.*

---

## 7. Success Criteria

1. **Host Inviolability**: Zero chance of an unapproved agent command bricking the host operating system.
2. **Instant Recovery**: 100% of failed configuration changes recoverable via a single reboot or rollback command.
3. **Structured API Completeness**: The agent never has to run unparsed, raw shell commands to check system health, network, or hardware status.
4. **Developer Ergonomics**: A sub-second keyboard-driven experience that is faster and more powerful than standard macOS or Ubuntu environments.
