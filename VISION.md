# ISOLinear Vision & Mission Statement 🛸

> **"Computer, pull up a schematic of the warp core."**
> **"Computer, turn down the screen brightness — and that screensaver is ugly, let's make it a slow starfield instead."**
> **"Computer, open the document I just downloaded."**
>
> *The Star Trek Ship's Computer Operating System — built on declarative NixOS, Wayland, Quickshell, and reversible autonomy.*

---

## 1. Mission Statement

On a 24th-century starship, crew members do not browse app stores, hunt through nested settings menus, wrestle with package managers, or hand-edit dotfiles. They do not keep the ship's computer trapped inside a browser tab or a locked-down sandbox container.

They express **intent**, and the **Computer brings the entire machine into compliance**:

* **Every switch and dial is conversational**: Adjusting screen brightness, changing a screensaver, pairing Bluetooth, routing audio, reorganizing monitors, or scheduling a background service should feel as effortless as asking a smart home to dim the lights.
* **Capabilities materialize on demand**: When you download a `.docx`, `.stl`, `.pcap`, or unfamiliar archive from email and double-click it—or simply ask *"Computer, open that file I just downloaded"*—you should never hit an *"Application not found"* dead end. The Computer understands what is needed and brings the OS into compliance: fetching a verified, binary-cached package on demand, or—when no off-the-shelf tool fits—**synthesizing a bespoke tool or native GUI on the fly** (just as Barclay steps into the Holodeck to conjure a custom human-machine interface).
* **Interfaces are generated, not pre-baked**: Ask *"Pull up a live schematic of my network and power draw"* and the Computer generates a crisp, native Wayland panel right on screen—and dismisses or evolves it when you ask.
* **Building blocks are shareable**: Every capability, widget, screensaver, or custom tool the Computer synthesizes is a pure, content-addressed **Isolinear Chip** (a declarative Nix flake bundle) that can be shared across users and machines so the whole community benefits from faster, reproducible creation.

**ISOLinear's mission is to make an AI agent the primary, ambient, malleable interface of a complete Linux operating system—running free across the machine rather than siloed in a container, made safe by mathematical reversibility rather than restrictive cages.**

---

## 2. The Core Inversion: Freedom Through Reversibility

Today's computing ecosystem is stuck in a false dichotomy:
1. **Siloed chatbots & caged containers**: Keep the AI trapped in a browser tab or narrow sandbox where it cannot actually operate your computer, change your settings, open your files, or reshape your desktop.
2. **YOLO host access on mutable OSes**: Give an agent root/shell access on Ubuntu or macOS, where imperative mutations (`apt`, `pip`, `sed -i /etc/...`, opaque GUI databases) silently rot the machine and one mistake breaks boot or leaks credentials.

**ISOLinear rejects both extremes.** Agents *should* run free across the entire operating system as the primary user interface—**on top of an OS where every configuration, package, theme, and interface is declarative source code with instant, deterministic undo.**

### Why NixOS + Wayland + Quickshell Makes This Possible

| Traditional Mutable OS | ISOLinear (Declarative Malleable OS) |
| :--- | :--- |
| Settings scattered across `dconf`, registry blobs, `/etc`, and ad-hoc dotfiles. | Every OS switch, service, theme token, keybinding, and package lives in one Git-versioned **Nix Flake**. |
| Installing an app to view one file leaves permanent dependency rot. | **`nix run` / ephemeral closures** materialize verified packages on demand with zero host pollution, and promote to permanent only if desired. |
| GUI tools require slow native compilation or heavy Electron wrappers. | **Hyprland (Lua)** and **Quickshell (Qt6/QML)** hot-reload native GPU-accelerated Wayland themes, screensavers, and custom panels in **under a second**. |
| A bad change risks bricking the workstation. | Every system state is an immutable **NixOS generation** + **Btrfs snapshot** + **Git commit**. *"Computer, undo that"* is mathematically guaranteed. |

### The Real Trust Boundary

Freedom does not mean recklessness. ISOLinear draws the boundary between **reversible machine malleability** and **irreversible human harm**:

* **Broad freedom (reversible)**: OS dials, appearance, themes, screensavers, window layouts, user files (`~/Downloads`, `~/Documents`, workspaces), on-demand packages, generative QML panels, and declarative NixOS/Home-Manager adaptations—all recorded in Universal Memory and backed by Git, Nix generations, and Btrfs rollback.
* **Strict protection (irreversible)**: Personal secrets & credentials (`~/.ssh`, `~/.gnupg`, system keyrings, browser auth cookies), permanent destructive deletions, and unapproved external network exfiltration.
* **The Holodeck's true role**: The Holodeck (`bwrap` + ephemeral Git worktrees + headless QEMU MicroVMs) is **not a prison to keep the Computer away from the OS**—it is the **Computer's own workbench and containment field**, where it safely opens untrusted downloaded files, compiles and tests bespoke tools, and validates risky OS mutations before grafting them onto the live ship.

---

## 3. The Five-Tier Latency & Capability Model

A Ship's Computer only feels magical if simple requests are instantaneous and complex requests are seamless. Not every request should trigger a full OS rebuild:

| Tier | Latency | Mechanism | Examples |
| :--- | :--- | :--- | :--- |
| **Tier 0: Direct OS Dials** | `< 200 ms` | Typed MCP tools over native D-Bus & Wayland IPC (`sensor-array`) | *"Turn down brightness to 40%"*, *"Mute audio"*, *"Connect to Bluetooth headphones"*, *"Lock the screen"*, *"Switch to workspace 2"* |
| **Tier 1: Live Hot-Reload Canvas** | `< 2 s` | Dynamic Quickshell QML applets/overlays + Hyprland Lua live reload + Git-versioned state | *"The screensaver is ugly, make it a minimal orbital clock"*, *"Pull up a live schematic of CPU temps and network traffic"*, *"Switch to a warmer dark theme"* |
| **Tier 2: Just-In-Time Capabilities** | `2–15 s` | Smart XDG MIME Intent Opener (`isolinear-open`) + binary-cached `nix run` (sandboxed in Holodeck for untrusted files) | Double-click a downloaded `.docx`, `.stl`, or `.pcap` → Computer resolves the right Nix package, opens it seamlessly, and asks *"Keep this permanently?"* |
| **Tier 3: Self-Modifying OS** | `10–60 s` | Auto-imported `modules/adaptive/` Nix modules in the live flake + pre-flight eval/dry-build/MicroVM check + atomic `nixos-rebuild switch` | *"Run a local media server on boot"*, *"Enable printing support"*, *"Install KiCad permanently"*, *"Undo that system change"* |
| **Tier 4: Generative Software & Isolinear Chips** | `seconds–mins` | Synthesize a bespoke tool or QML micro-app inside the Holodeck, verify it, launch it, and package it as a shareable **Isolinear Chip** | *"Build me a visual diff dashboard for these CSV files"*, *"Pull the community starfield-screensaver chip"* |

---

## 4. Isolinear Chips: Cross-User Shareable Building Blocks

The name **ISOLinear** carries four intertwined meanings:
1. **`.iso`**: Bit-reproducible, bootable installation media built directly from the flake.
2. **Isolation**: The Holodeck containment workbench for untrusted files, bespoke builds, and speculative OS verification.
3. **Linearity**: Immutable, strictly versioned generational timelines with instantaneous rollback.
4. **Isolinear Chips** *(24th-century Federation heritage)*: Modular, plug-and-play software & interface building blocks.

An **Isolinear Chip** is a small, self-contained, content-addressed **Nix flake** with a standard manifest (`chip.toml`) that can bundle any combination of:
* A **Quickshell QML component** (custom widget, schematic, dashboard, or screensaver),
* A **NixOS / Home-Manager declarative module** (services, packages, MIME handlers, themes), and/or
* A **capability script or tool** (packaged cleanly with all dependencies pinned).

Because chips are pure Nix flakes, users can publish verified creations to a shared community registry + binary cache (e.g., Cachix/Attic). When your Computer needs a capability someone else's Computer already perfected, it pulls the pre-built chip by cryptographic hash in seconds instead of reinventing it from scratch—or forks and customizes it to your taste.

---

## 5. Five-Layer Architectural Anatomy

```
┌────────────────────────────────────────────────────────────────────────┐
│  LAYER 5: Universal Memory (`timeline.db`)                             │
│  Local SQLite WAL + FTS5 black-box recorder: actions, failures,        │
│  terminal stderr/context, recent downloads, service alerts & rollbacks │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 4: The Ship's Computer & Dynamic Canvas (`agent-bridge` + QML)  │
│  Multi-turn LLM Core (API + local) • Quickshell Ambient HUD •          │
│  Dynamic QML Applet Host • Push-to-Talk Voice • Approval & Undo Ledger │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 3: The Sensor Array (`sensor-array` MCP Bus)                    │
│  Typed JSON-RPC 2.0 over D-Bus (systemd, NM, BlueZ, UPower, MPRIS),    │
│  Brightness/Display, PipeWire, Hyprland IPC, and Smart Intent Opener   │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 2: The Holodeck Workbench (`holodeck`)                          │
│  Rootless Bubblewrap (`bwrap`) containment • Ephemeral Git Worktrees • │
│  Real Nix dev-env synthesis • Headless QEMU MicroVM verification       │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 1: The Declarative Immutable Substrate (NixOS Flake)            │
│  Disko LUKS2 + Btrfs + Ephemeral Root (`erase-root`) • Auto-imported   │
│  `modules/adaptive/` • Atomic Generations • Instant Rollback           │
└────────────────────────────────────────────────────────────────────────┘
```

### Hardware & Target Strategy

* **Primary Iteration Target (`x86_64` KVM/QEMU VM)**: Fast binary-cache hits, full RAM for self-rebuilding Nix flakes, rapid graphical Wayland + Quickshell iteration without hardware/bootloader detours.
* **Bare-Metal Workstation (`x86_64-linux`)**: Full daily-driver desktop with Disko LUKS2/Btrfs impermanence, GPU profiles, Polkit GUI elevation, Wi-Fi/Bluetooth, lockscreen, and durable user persistence.
* **Bare-Metal "Bridge Console" Appliance (`aarch64-linux`, Raspberry Pi 4 4 GB)**: Dedicated physical kiosk connected to a monitor and microphone, using a remote/API LLM and Nix remote builders for heavy evaluations—proving ISOLinear works as a real physical Star Trek console with real Wi-Fi, Bluetooth, audio, and display hardware.
