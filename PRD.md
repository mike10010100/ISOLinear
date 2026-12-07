# ISOLinear: Product Requirements Document (PRD)

> **"Computer, make it so."**
> *Product architecture, everyday user scenarios, current baseline, and phased engineering roadmap for the Star Trek Ship's Computer OS.*

---

## 1. Executive Summary

> **See also**: [🛸 `VISION.md` — Mission Statement & First-Principles Vision](./VISION.md) for the philosophical foundation, the "Freedom Through Reversibility" principle, the 5-Tier Latency Model, and the Isolinear Chips architecture.

**ISOLinear** is an intent-driven, declarative, self-synthesizing Linux operating system built on **NixOS**, **Hyprland (Wayland)**, **Quickshell (Qt6/QML)**, and pure safe **Rust** MCP daemons.

Rather than bolting a chatbot onto a fragile mutable distribution—or caging an agent inside a narrow developer container—ISOLinear turns the **entire operating system** into a malleable, declarative, instantaneously reversible canvas operated directly by an ambient AI Computer.

---

## 2. Core User Scenarios (What Success Looks Like)

### Scenario 1: Smart-Home-Simple OS Dials (Tier 0 — `< 200 ms`)
* **User**: *"Computer, turn the screen brightness down to 35% and connect my Sony headphones."*
* **Computer**: Invokes typed `sensor-array` MCP tools (`display_set_brightness`, `bluetooth_connect`) directly over sysfs/D-Bus. No shell scraping, sub-second response, logged in Universal Memory.

### Scenario 2: Live Aesthetics & Screensaver Redesign (Tier 1 — `< 2 s`)
* **User**: *"The screensaver is ugly, let's change it to a minimal dark starfield with a subtle cyan clock."*
* **Computer**: Generates a clean Quickshell QML screensaver module in the live hot-reload canvas (backed by Git + Undo Ledger), reloads it immediately, and presents a live preview. If the user says *"make the stars slower"* it iterates in under a second; if the user says *"undo that"*, the previous screensaver returns instantaneously.

### Scenario 3: On-Demand Compliance for Downloaded Files (Tier 2 — `seconds`)
* **User** downloads `quarterly-report.docx` or `bracket.stl` from email and double-clicks it (or says *"Computer, open that file I just downloaded"*).
* **Computer**: `isolinear-open` (registered XDG MIME handler) notices no local handler is installed, identifies the MIME type and best verified Nixpkgs application (e.g., LibreOffice / `f3d`), materializes it via binary-cached `nix run` (inside a Holodeck `bwrap` sandbox for untrusted downloads), opens the document seamlessly, and offers a single click or voice prompt (*"Keep this permanently?"*) to promote it into `modules/adaptive/`.

### Scenario 4: On-the-Fly Schematics & Bespoke Interfaces (Tier 1 / Tier 4)
* **User**: *"Computer, pull up a live schematic of my network interfaces, active services, and disk usage."*
* **Computer**: Synthesizes a native Quickshell QML panel wired to live `sensor-array` telemetry and opens it immediately as a Wayland surface—like Barclay conjuring a custom console on demand. Optionally saves and shares it as an **Isolinear Chip**.

### Scenario 5: Self-Evolving OS Configuration (Tier 3 — `10–60 s`)
* **User**: *"Computer, enable printing support and run Syncthing in the background."*
* **Computer**: Inspects the live host flake, writes a clean declarative Nix module under `modules/adaptive/` (auto-imported by the host configuration), validates it in a detached Git worktree (`nix flake check` / `nixos-rebuild dry-build`, plus `holodeck test-vm` with guest unit assertions for high-impact changes), presents a crisp confirmation card, and switches generations live via Polkit (`hyprpolkitagent` + `pkexec`). *"Computer, undo that"* rolls back both the file and the active generation.

### Scenario 6: Omniscient Troubleshooting & Cross-User Chips (Layer 5 & Tier 4)
* **User**: *"Computer, why did that command fail two minutes ago?"* or *"Check if there's an Isolinear Chip for controlling Hue lights."*
* **Computer**: Queries Universal Memory (`timeline.db`, including captured command stderr and systemd crash logs) to explain the exact root cause without copy-pasting—or pulls a pre-verified community Isolinear Chip flake by hash.

---

## 3. Technical Stack

| Layer | Technology | Rationale |
| :--- | :--- | :--- |
| **Immutable Substrate** | **NixOS Flake + Disko (LUKS2/Btrfs) + Impermanence** | Every OS switch is declarative text; atomic generations and Btrfs snapshots guarantee instant rollback. |
| **Compositor** | **Hyprland (Wayland, Lua config)** | Dynamic tiling, live hot-reloadable Lua config, structured JSON IPC socket. |
| **Ambient HUD & Generative UI** | **Quickshell (Qt6/QML) + Wayland Layer Shell** | Native GPU-accelerated UI that hot-reloads generated QML panels, dashboards, and screensavers in `< 1s`. |
| **OS Telemetry & Control Bus** | **Rust (`sensor-array` — `zbus` + MCP JSON-RPC 2.0)** | Safe, zero-panic (`#![forbid(unsafe_code)]`) typed interface to D-Bus, Wayland IPC, audio, brightness, and Holodeck. |
| **Workbench & Containment** | **Rust (`holodeck` — `bwrap` + Git worktrees + QEMU)** | Rootless namespace containment for untrusted files, bespoke builds, Nix dev-envs, and MicroVM validation. |
| **Ship's Computer Core** | **Rust (`agent-bridge` — multi-provider LLM + Ledger)** | Streaming multi-turn orchestrator (API + local LLMs), transactional `ProposalStore`, LIFO Undo Ledger, and voice capture. |
| **Universal Memory** | **SQLite WAL + FTS5 (`timeline.db`)** | Private, local, LUKS2-encrypted black-box recorder of actions, failures, context, and rollbacks. |
| **Shareable Building Blocks** | **Isolinear Chips (Nix Flakes + `chip.toml`)** | Content-addressed, cross-user shareable bundles of Nix modules, QML UIs, and tools. |

---

## 4. Honest Current Baseline (`v0.6.0`)

Before starting the phased Ship's Computer build-out, here is what is **already real and verified** in the codebase:
* **Layer 1 (NixOS Flake)**: Evaluable and buildable `workstation`, `vm`, and `iso` configurations with Disko GPT/LUKS2/Btrfs, Stage-1 initrd `erase-root` wipe with 14-day `/old_roots` archive, UWSM + Hyprland (Lua), greetd/tuigreet, Kitty, Mako, and Quickshell user service.
* **Layer 2 (`holodeck`)**: Rootless `bwrap --unshare-all --clearenv` runner, RAII detached Git worktree + host diff capture, headless QEMU MicroVM boot harness, and Nix package name validation.
* **Layer 3 (`sensor-array`)**: MCP JSON-RPC 2.0 server (`--stdio` + `0600` Unix socket, 1 MiB bounded line reads, 18 tools across systemd, NetworkManager, UPower, PipeWire/MPRIS, Hyprland IPC, Holodeck, and Timeline) plus background systemd failure watcher (*Yellow Alert*).
* **Layer 4 (`agent-bridge` + `shell.qml`)**: Quickshell top telemetry bar + modal overlay (`SUPER + Space`), toggle push-to-talk voice (`SUPER + C` + `pw-record` + `whisper-cli`), streaming Ollama & OpenAI client, persistent `SessionStore`, `ProposalStore`, and LIFO Time-Travel Undo Ledger (`git apply` / `git apply -R` + file snapshots).
* **Layer 5 (`timeline.db`)**: Local SQLite WAL + FTS5 + BM25 store (10,000-row cap) with automatic auditable tool logging, systemd failure capture, and non-blocking shell failure hook.

**What has been cleaned up in `v0.6.0`**: Removed canned developer demo theater (hardcoded Ollama/ROCm snippet template, hardcoded C++ `src/main.cpp` `sed` memory-leak fixture, hardcoded workspace-2 `nvim`/`localhost:3000` layout demo, and stale audit snapshots) so the codebase is clean and ready for the real Ship's Computer phases.

---

## 5. Phased Engineering Roadmap

Each phase is built, verified with `real-testing` and full Nix/Rust CI gates, and merged via dedicated Pull Requests into `main`.

### Phase 1: Complete the OS Control Surface & Living Desktop *(Completed in `v0.7.0`)*
* [x] **Missing OS Dials in `sensor-array` (27 MCP tools)**:
  * Display brightness (`display_get_brightness`, `display_set_brightness` via sysfs + `logind` D-Bus / `brightnessctl`).
  * Bluetooth (`bluetooth_get_status`, `bluetooth_control` via BlueZ D-Bus).
  * System health & session (`system_get_health` pure-Rust `/proc` + `hwmon`/`thermal_zone`; `system_session_control` lock + confirm-gated suspend/reboot/poweroff).
  * Desktop notifications & clipboard (`notify_send` via `org.freedesktop.Notifications` D-Bus; bounded `clipboard_get`/`clipboard_set`).
* [x] **Redraw the Trust Boundary (Freedom + Reversibility)**:
  * Expanded `isolinear-core` allowed roots to everyday user directories (`~/Downloads`, `~/Documents`, `~/Desktop`, `~/Pictures`, `~/Videos`, `~/Music`, `~/Public`, `~/Templates`) while protecting credentials (`.ssh`, `.gnupg`, `.aws`, `.kube`, `.docker`, `.mozilla`, `keyrings`, `secrets`).
  * Replaced the rigid 11-app allowlist in `hyprland_dispatch` with safe desktop application and `/nix/store/.../bin/...` launching while blocking shell breakout and unvalidated host paths.
* [x] **Living Desktop Essentials**:
  * Added `services.hyprpolkitagent`, `programs.hyprlock` (`SUPER + SHIFT + L`), `services.hypridle`, `hardware.bluetooth`, `firefox`, `neovim`, `pavucontrol`, `networkmanagerapplet`, `xdg-utils`, and impermanence persistence for `.mozilla`, `.config/isolinear`, and `.config/nvim`.
* [x] **Event-Driven Yellow Alert Watcher**:
  * Upgraded `sensor-array` systemd failure watcher to subscribe directly to `org.freedesktop.systemd1.Manager` `JobRemoved` D-Bus signals.

### Phase 2: Dynamic QML Canvas & Live Hot-Reload Aesthetics *(Completed in `v0.8.0`)*
* [x] **Dynamic QML Applet Host**:
  * Upgraded Quickshell (`shell.qml`) with a floating Dynamic QML Canvas `PanelWindow`, fullscreen Live Screensaver Preview `PanelWindow`, and Quickshell IPC handlers (`reloadCanvas`, `dismissCanvas`, `reloadTheme`, `previewScreensaver`) so the Computer synthesizes, validates (`validate_qml_source`), and hot-loads native Qt6/QML schematics, dashboards, and screensavers into `~/.local/state/isolinear/canvas/` in `< 2 seconds` with LIFO rollback via `canvas_undo` and the unified Execution Ledger.
* [x] **Live Theme, Wallpaper & Screensaver Engine**:
  * Decoupled live visual tokens (`~/.config/isolinear/theme.json`, 5 presets, 4 GPU-accelerated wallpaper styles, 4 screensaver templates, live Hyprland border/rounding/gaps/blur IPC sync) with 6 new MCP tools (`canvas_render_qml`, `canvas_list_panels`, `canvas_dismiss`, `canvas_undo`, `theme_get`, `theme_set` — 33 total) and instant rollback via *"Computer, undo that"*.

### Phase 3: Smart Intent Opener & On-Demand Capability Engine *(Completed in `v0.9.0`)*
* [x] **Smart XDG MIME Handler (`isolinear-open`)**:
  * Implemented pure-Rust magic-byte/extension MIME detection & capability resolution (`isolinear-core::opener`), standalone `isolinear-open` binary & `isolinear-agent open` CLI, Home Manager XDG `.desktop`/`mimeApps` registration (`home/modules/desktop/opener.nix`), and `intent_open_file` MCP tool resolving native apps → binary-cached `nix run` → isolated Holodeck preview for untrusted `~/Downloads` payloads → reversible permanent promotion via `ProposalStore`.
* [x] **Real Holodeck Upgrades**:
  * Added flake-pinned `nix print-dev-env --json` resolution and `flake.nix` generation (`holodeck::synth`).
  * Added `ResourceLimits` (`ulimit` memory/CPU/PID caps) and concurrent bounded stdout/stderr streaming (`stdout_truncated`/`stderr_truncated`) in `holodeck::sandbox`.
  * Implemented persistent multi-step worktree sessions (`WorktreeSessionManager`) exposed via 4 new MCP tools (`holodeck_session_create`, `holodeck_session_exec`, `holodeck_session_diff`, `holodeck_session_destroy` — 38 MCP tools total).

### Phase 4: General-Purpose Ship's Computer Core & Self-Modifying OS *(Completed in `v0.10.0`)*
* [x] **Real Multi-Turn Agent Core**:
  * Upgraded `agent-bridge` with native Anthropic Messages and Google Gemini SSE streaming alongside Ollama & OpenAI, raised multi-turn tool loop to 20 turns (`ISOLINEAR_MAX_TURNS`), added 4 new MCP tools (`fs_list`, `fs_read`, `nix_search`, `os_validate_adaptive_module` — 42 tools total), and injected live ambient OS context (`~/Downloads` + recent `timeline.db` failures).
  * Upgraded Quickshell HUD (`shell.qml`) to a scrollable multi-turn conversation thread with `[ CLEAR ]` and a live `[ ■ ABORT ]` cancel button.
* [x] **True Self-Modifying Declarative OS (`modules/adaptive/`)**:
  * Added `modules/adaptive/default.nix` auto-importer wired into `hosts/workstation/default.nix`.
  * Implemented real detached-worktree pre-flight validation (`os_validate_adaptive_module`: `nix-instantiate --parse` → `git add` → `nix flake check --no-build` → optional `dry-build` / MicroVM boot test) and guest systemd unit failure assertions in `holodeck::simulation`.
* [x] **Rich Context in Universal Memory**:
  * Enabled Kitty local Unix-socket remote control (`allow_remote_control = "socket-only"`), upgraded the shell failure hook + `record-shell-failure --stderr-excerpt` to store bounded terminal error output in `timeline.db`, and added `isolinear-agent context`.

### Phase 5: Isolinear Chips & Bare-Metal Targets *(Completed in `v1.0.0`)*
* [x] **Isolinear Chips Specification & Registry**:
  * Formalized the `chip.toml` + reproducible Nix flake schema with zero-dependency FIPS 180-4 SHA-256 content addressing (`isolinear-core::chips`) and shipped 3 verified starter chips in `chips/` (`warp-core-monitor`, `deep-space-screensaver`, `media-studio-module`, installed to `/etc/isolinear/chips` on all hosts).
  * Implemented the standalone `isolinear-chip` CLI (`search`, `list`, `inspect`, `create`, `install`, `export`) and 4 new MCP tools (`chip_search`, `chip_create`, `chip_install`, `chip_export` — 46 MCP tools total) with live Dynamic QML Canvas activation and unified Time-Travel Undo integration.
* [x] **Bare-Metal Workstation & Raspberry Pi 4 "Bridge Console"**:
  * Added declarative hardware profiles (`modules/hardware/default.nix`: `auto`/`intel`/`amd`/`nvidia` GPU, CUPS + Avahi printing, suspend control) and guided installer wrapper (`scripts/install-isolinear.sh`, packaged as `isolinear-install` in the live ISO).
  * Added `nixosConfigurations.pi4` (`aarch64-linux`, `hosts/pi4/default.nix`) tailored for Raspberry Pi 4 (4 GB RAM) with zstd zramSwap, VC4/V3D CMA tuning, `nix.distributedBuilds`, and remote/API LLM defaults.

---

## 6. Success Criteria

1. **Effortless Compliance**: Common everyday requests (*"turn down brightness"*, *"change the screensaver"*, *"open this downloaded file"*, *"pull up a live system schematic"*) work naturally without manual package hunting or dotfile editing.
2. **Reversibility Over Restriction**: The Computer operates freely across the OS while every mutation—live QML, theme, package, or NixOS generation—is cleanly reversible via *"Computer, undo that"* or a reboot.
3. **Protected Irreversibles**: Personal credentials (`~/.ssh`, `~/.gnupg`, keyrings) and untrusted downloaded payloads remain strictly guarded.
4. **Light-Switch Latency**: Direct dials execute in `< 200 ms`; visual/UI changes hot-reload in `< 2 s`; full OS rebuilds happen only when system-level state actually changes.
5. **Shareable Ecosystem**: Any synthesized UI, screensaver, or capability can be exported and shared as a reproducible **Isolinear Chip**.
