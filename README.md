# ISOLinear 🛸

> **The Star Trek Ship's Computer Operating System.**
> *An intent-driven, self-synthesizing Linux OS built on declarative NixOS, Hyprland, Quickshell, and reversible autonomy.*

---

[![NixOS](https://img.shields.io/badge/NixOS-Unstable-blue.svg?logo=nixos&logoColor=white)](https://nixos.org)
[![Compositor](https://img.shields.io/badge/Compositor-Hyprland-brightgreen.svg?logo=wayland&logoColor=white)](https://hyprland.org)
[![Protocol](https://img.shields.io/badge/Agent_Protocol-MCP-orange.svg)](https://modelcontextprotocol.io)
[![License](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

---

## What is ISOLinear?

Most "AI desktop" projects either trap an assistant inside a browser tab / narrow container where it cannot operate your machine, or hand an agent raw shell access over a mutable OS where every tweak causes irreversible drift.

**ISOLinear** flips the model: **let the Ship's Computer run free as the primary interface of the entire machine, made safe by declarative immutability and mathematical rollback.**

* **Every Switch & Dial Is Conversational**: Ask *"turn down the screen brightness"*, *"mute audio"*, or *"the screensaver is ugly, let's change it"*—every layer of the OS is declarative code (NixOS + Hyprland Lua + Quickshell QML) that the Computer can inspect, reshape, and roll back instantaneously.
* **On-Demand Compliance**: Download an unfamiliar file or need a bespoke dashboard? Instead of manually hunting installers, the Computer resolves safe, binary-cached Nix packages on demand, hot-reloads native Wayland QML interfaces on the fly, or builds custom tools in its Holodeck workbench.
* **Freedom Through Reversibility**: The OS is a pure function of a Nix flake with an ephemeral Btrfs root, Git-versioned state, a LIFO Time-Travel Undo Ledger (*"Computer, undo that"*), and atomic generational rollbacks—while credentials (`~/.ssh`, `~/.gnupg`, keyrings) and untrusted payloads stay strictly protected.
* **Isolinear Chips**: Synthesized widgets, screensavers, tools, and system modules are pure Nix flakes designed to be shared across users and machines for faster creation.

### The Quadruple Resonance
1. **`.iso`**: Bootable, bit-reproducible installation media generated directly from the Nix flake.
2. **Isolation**: The Holodeck workbench (`bwrap`, detached Git worktrees, QEMU MicroVMs) for safely handling untrusted files, bespoke builds, and speculative OS verification.
3. **Linearity**: Immutable, strictly versioned generational timelines with instant rollback.
4. **Isolinear Chips** *(24th-century Federation heritage)*: Modular, shareable Nix-flake capability & UI building blocks.

---

## Documentation

* 🛸 **[Mission Statement & Vision (`VISION.md`)](./VISION.md)** — The Ship's Computer thesis, Freedom Through Reversibility, the 5-Tier Latency Model, Isolinear Chips, and hardware strategy.
* 📖 **[Product Requirements & Phased Roadmap (`PRD.md`)](./PRD.md)** — Concrete everyday scenarios, honest `v0.6.0` baseline, and the 5-phase engineering roadmap.
* 🛠️ **[Engineering Standards (`AGENTS.md`)](./AGENTS.md)** — Safe-Rust invariants, `real-testing` verification rules, Nix hermeticity, and branch governance.

---

## Architecture

```
┌────────────────────────────────────────────────────────────────────────┐
│  LAYER 5: Universal Memory (`timeline.db`)                             │
│  Local SQLite WAL + FTS5 black-box recorder & failure telemetry        │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 4: Ship's Computer & Ambient HUD (`agent-bridge` + Quickshell)  │
│  Multi-turn LLM Core • Wayland Layer-Shell HUD • Voice • Undo Ledger   │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 3: The Sensor Array (`sensor-array` MCP Bus)                    │
│  Structured JSON-RPC 2.0 over D-Bus, systemd, PipeWire, Hyprland IPC   │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 2: The Holodeck Workbench (`holodeck`)                          │
│  Bubblewrap containment • Detached Git worktrees • QEMU MicroVM tests  │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 1: Declarative Immutable Core (NixOS Flake)                     │
│  Disko LUKS2 + Btrfs • Ephemeral Root (`erase-root`) • Generations     │
└────────────────────────────────────────────────────────────────────────┘
```

---

## Repository Structure

```
ISOLinear/
├── flake.nix             # Flake entrypoint: workstation, vm, iso, pi4, packages, devShell
├── disko.nix             # Declarative disk layout (LUKS2 + Btrfs + ephemeral root)
├── chips/                # Starter content-addressed Isolinear Chips (QML panels, screensavers, NixOS modules)
├── hosts/
│   ├── iso/              # Bootable installer ISO definition (+ guided `isolinear-install`)
│   ├── pi4/              # Raspberry Pi 4 (4 GB RAM, aarch64-linux) "Bridge Console" target
│   └── workstation/      # Primary workstation host (+ vm specialisation)
├── modules/
│   ├── isolinear.nix     # Unified NixOS option schema (`isolinear.*`)
│   ├── core/             # Base NixOS system + Stage-1 initrd impermanence
│   ├── desktop/          # Hyprland (UWSM), greetd/tuigreet, portals, typography
│   ├── hardware/         # Bare-metal GPU profiles (auto/intel/amd/nvidia), printing, suspend
│   ├── adaptive/         # Auto-imported declarative NixOS modules generated by the Computer
│   ├── sensor-array/     # Systemd user daemon for the MCP telemetry/control bus
│   └── holodeck/         # Bubblewrap & user-namespace setup
├── home/                 # Home-Manager environment (Hyprland Lua, Kitty, Mako, Quickshell HUD, XDG opener)
├── pkgs/
│   ├── isolinear-core/   # Shared domain types, error models, path guards, MIME opener & Isolinear Chips
│   ├── holodeck/         # Bubblewrap sandbox, Git worktree sessions, Nix synth & MicroVM harness
│   ├── sensor-array/     # Rust MCP daemon (46 tools: D-Bus, Hyprland, Canvas, Chips, Timeline, Yellow Alert)
│   └── agent-bridge/     # `isolinear-agent`, `isolinear-open`, and `isolinear-chip` CLIs + LLM orchestrator
├── scripts/
│   └── install-isolinear.sh  # Guided bare-metal & Pi 4 installer wrapper (`--dry-run` supported)
├── VISION.md             # Mission Statement & First-Principles Architecture
└── PRD.md                # Product Requirements Document & 5-Phase Roadmap
```

---

## Quickstart

```sh
# Enter the dev shell (requires direnv, or run `nix develop`)
direnv allow

# Evaluate the flake and build all custom Rust packages hermetically
nix flake check
nix build .#packages.x86_64-linux.isolinear-core \
          .#packages.x86_64-linux.holodeck \
          .#packages.x86_64-linux.sensor-array \
          .#packages.x86_64-linux.agent-bridge --no-link

# Build the bootable installer ISO or headless test VM
nix build .#iso          # -> result/iso/*.iso
nix build .#vm           # -> result/bin/run-workstation-vm
```

### Installing onto Bare Metal or Raspberry Pi 4

```sh
# Preview the guided bare-metal workstation install plan safely (no disk changes):
./scripts/install-isolinear.sh --target workstation --disk /dev/nvme0n1 --gpu auto --dry-run

# Or run directly inside the live installer ISO (also packaged as `isolinear-install`):
sudo isolinear-install --target workstation --disk /dev/nvme0n1 --gpu auto

# Raspberry Pi 4 (4 GB RAM, aarch64-linux) "Bridge Console":
# Boot NixOS aarch64 on your Pi 4, export ANTHROPIC_API_KEY (or GEMINI_API_KEY / OPENAI_API_KEY), and switch:
sudo nixos-rebuild switch --flake github:mike10010100/ISOLinear#pi4
```

---

## Current Capabilities (`v1.8.0`)

### The Sensor Array (`sensor-array` — 62 Built-In MCP Tools + Dynamic `mcp_tool` Chips)
Connect via `sensor-array --stdio` or `/run/user/$UID/sensor-array.sock`:
* **Real-Time Ship's Computer Voice & Offline TTS (`isolinear-agent voice --listen`, `isolinear-agent speak`)**: Hands-free PipeWire energy-based VAD with optional `"Computer"` wake-word gating, offline neural/local TTS (`piper-tts` ONNX or lightweight `espeak-ng`), live Ambient HUD `[ 🔊 VOICE ]` / `[ 🎙 HANDS-FREE ]` pills, and instant mid-flight speech interruption (barge-in, `Esc`, or `[■ SPEAKING]`)
* **Privacy-Gated Vision, On-Screen Annotations & Opt-In GUI Fallback**: `screen_capture`, `canvas_annotate`, `canvas_clear_annotations`, `input_act`, `input_abort`, `input_resume` (`SUPER+SHIFT+Escape` kill-switch)
* **Interactive "Barkley HMI" Dynamic QML Canvas & Live Aesthetics**: `canvas_render_qml` (with injected `liveTelemetry` + safe allowlisted `hmiBridge` OS-control callbacks & built-in `control_console` / `streaming_console` templates), `canvas_list_panels`, `canvas_dismiss`, `canvas_undo`, `theme_get`, `theme_set`
* **First-Boot Neural Engine Onboarding & Live Model Switcher**: Persistent `~/.config/isolinear/llm.json` (with separate `0600` `llm.secret`), `llm_get_config`, `llm_set_config`, `llm_list_models`, `isolinear-agent llm`, clickable Quickshell HUD model pill + inline provider/model drawer (probe Ollama/OpenAI/Anthropic/Gemini & switch models live with zero restart)
* **Standing Orders — Verifier-Gated Autonomous Background Watchers**: `orders_create`, `orders_list`, `orders_run_now`, `orders_toggle`, `orders_delete` + `isolinear-agent orders`, 5s background Tokio scheduler inside `sensor-array` (zero LLM polling tokens), deterministic predicates (`contains`, `not_contains`, `json_number_gt`, `json_number_lt`, `json_array_non_empty`, `is_error`), cooldown suppression, SHA-256 audit digests in `timeline.db`, and top-bar `◎ ORDERS` pill in Quickshell
* **Isolinear Chips & Runtime Self-Extending MCP Tools**: `chip_search`, `chip_create`, `chip_install`, `chip_verify` (deterministic Bubblewrap Holodeck verification stamping cryptographic `VerifierMark` bound to `tool.sh` + `tool.json` SHA-256 digests), `chip_remove`, `chip_export`, plus live dynamic registration of verified `mcp_tool` chips directly into `tools/list` and `tools/call`
* **Workspace FS, Nix Search & Adaptive OS Pre-Flight**: `fs_list`, `fs_read`, `nix_search`, `os_validate_adaptive_module`
* **Smart Intent Opener & Stateful Holodeck**: `intent_open_file`, `holodeck_exec`, `holodeck_synthesize`, `holodeck_test_vm`, `holodeck_session_create`, `holodeck_session_exec`, `holodeck_session_diff`, `holodeck_session_destroy`
* **Systemd (`zbus` + event-driven `JobRemoved` watcher)**: `systemd_list_units`, `systemd_get_unit_status`, `systemd_restart_unit`, `systemd_get_unit_logs`
* **Network & Bluetooth (`zbus`)**: `network_get_status`, `network_scan_wifi`, `bluetooth_get_status`, `bluetooth_control`
* **Display & System Health (sysfs/proc/`logind`)**: `display_get_brightness`, `display_set_brightness`, `system_get_health`, `system_session_control`
* **Power (`zbus`)**: `power_get_status`
* **Audio, Media & Desktop (`wpctl` + MPRIS2/Notifications `zbus` + Wayland clipboard)**: `audio_get_status`, `audio_set_volume`, `media_control`, `notify_send`, `clipboard_get`, `clipboard_set`
* **Compositor (Hyprland IPC)**: `hyprland_get_workspaces`, `hyprland_get_windows`, `hyprland_dispatch`
* **Universal Memory (`timeline.db`)**: `timeline_query`, `timeline_record_event`

### The Holodeck (`holodeck`)
```sh
holodeck run -- echo "Hello from isolated workbench"
holodeck run --worktree ~/git/my-project --worktree-diff -- cargo test
holodeck synthesize --packages python3,jq,ripgrep -- python3 --version
holodeck test-vm --flake .#vm --timeout 60 --json
```

### Isolinear Chips & Smart Intent Opener (`isolinear-chip`, `isolinear-open`)
```sh
# Discover, inspect, install, and export content-addressed Isolinear Chips:
isolinear-chip search
isolinear-chip inspect warp-core-monitor
isolinear-chip install deep-space-screensaver

# Smart XDG MIME opener with automatic Holodeck isolation for downloads:
isolinear-open ~/Downloads/briefing.docx --dry-run --promote
```

### The Ambient HUD & Agent Bridge (`isolinear-agent`)
* **`SUPER + Space`**: Toggle the Quickshell Wayland Layer-Shell HUD overlay.
* **`SUPER + C`**: Toggle push-to-talk PipeWire voice capture + offline `whisper-cli` transcription.
* **Proactive Yellow Alert & Time-Travel Undo**: Background systemd failure monitoring, transactional approval cards (*"Computer, engage"*), and LIFO rollback (*"Computer, undo that"* / `isolinear-agent undo`).
* **Direct CLI**:
  ```sh
  isolinear-agent telemetry
  isolinear-agent llm-status
  isolinear-agent triage
  isolinear-agent timeline --only-errors --since 1800
  isolinear-agent run --prompt "Inspect network status"
  isolinear-agent undo --list
  ```

### Deploying ISOLinear (`v1.5.0`)

#### Turnkey Persistent UEFI KVM / Libvirt VM (`x86_64-linux`)
```sh
# Build a ready-to-boot UEFI GPT QCOW2 disk image (auto-expands root partition on boot):
nix build .#vm-image

# Copy, resize to 32 GB, and upload directly into libvirt's default pool:
cp result/isolinear-vm.qcow2 /tmp/isolinear.qcow2
chmod u+w /tmp/isolinear.qcow2
qemu-img resize /tmp/isolinear.qcow2 32G
virsh -c qemu:///system vol-upload --pool default isolinear.qcow2 /tmp/isolinear.qcow2
virsh -c qemu:///system start isolinear
```

#### Raspberry Pi 4 Bare-Metal SD Card (`aarch64-linux`)
```sh
# Build the flashable compressed aarch64 microSD image (requires an aarch64 builder or binfmt):
nix build .#packages.aarch64-linux.pi4-sd-image

# Flash to microSD (replace /dev/sdX with your target SD card device):
zstdcat result/sd-image/isolinear-pi4-sd*.img.zst | sudo dd of=/dev/sdX bs=4M status=progress oflag=sync
```
Once booted on the Pi 4, manage live updates with `sudo nixos-rebuild switch --flake .#pi4`.

---

## License

MIT © 2026 ISOLinear Contributors.
