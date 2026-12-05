# ISOLinear Vision & First-Principles Architecture 🛸

> **"Computer, run a level-1 diagnostic on primary subroutines, simulate the proposed configuration in Holodeck 3, and await my authorization before engaging."**  
> *A bottom-up, first-principles blueprint for the Agent-Native "Star Trek Computer" Operating System.*

---

## 1. The Vision: The Operating System as a Ship's Computer

On board a 24th-century Federation starship, the computer is not an application running inside a browser tab or a chatbot trapped in a terminal window. It is **the ambient intelligence of the vessel itself**:

1. **Omniscient**: It continuously monitors every subsystem—life support, warp plasma conduits, shield harmonics, and console operations—without requiring the crew to copy-paste log files into a prompt.
2. **Simulative ("The Holodeck")**: Before engineers modify warp field geometry or execute untrusted code, they say *"Computer, run a simulation."* The computer constructs a high-fidelity, hermetically isolated simulation, tests the failure boundaries, and reports whether the containment field holds.
3. **Approval-Gated ("Authorization Required")**: The computer never arbitrarily mutates life-critical ship systems in place. It presents verified telemetry and awaits an explicit human command—*"Engage"* or *"Make it so"*—with an instantaneous, deterministic rollback path if anomalies occur.
4. **Ambient & Diegetic**: Crew members summon it from anywhere via voice (*"Computer..."*) or tactile console controls. It responds with concise, structured telemetry and visual overlays that vanish the moment the task is complete.

**ISOLinear** brings this exact computing paradigm to bare-metal Linux workstations.

---

## 2. First Principles: Why 1970s Unix Breaks in the Agentic Era

Every mainstream operating system in use today (Linux distributions, macOS, Windows) inherits a foundational model from 1970s Unix:

> **The Teletype Assumption**: *A human operator sits at a terminal, manually types imperative shell commands, reads human-formatted ASCII text, and mutates state files under `/etc` and `$HOME` in place.*

When autonomous AI agents are introduced into a traditional Unix environment, three foundational assumptions collapse simultaneously:

### 2.1. The Mutability Hazard
In a conventional mutable OS, every command (`apt install`, `pip install`, `sed -i /etc/...`, `make install`) alters global host state in place. When generative agents iterate on build pipelines or system configurations:
- **State Drift**: Failed attempts leave behind orphaned packages, modified dotfiles, and half-written configs.
- **Credential Exposure**: Processes spawned by an agent inherit the user's UID and ambient access to `~/.ssh`, `~/.gnupg`, `~/.aws`, and browser session tokens.
- **Irreversible Breakage**: A single hallucinated `rm`, `chmod`, or broken driver configuration can render the host unbootable.

### 2.2. The Unstructured I/O Bottleneck
Unix pipes (`stdout`/`stderr`) were designed for human eyeballs, not machine reasoning. Forcing an AI agent to introspect the operating system by running `ps aux | grep`, `nmcli`, `wpctl`, or `journalctl` and scraping ad-hoc ASCII tables wastes context window tokens, introduces shell-escaping bugs, and breaks whenever CLI output formatting changes.

### 2.3. The Terminal-Centric UX Bottleneck
Current AI coding and system assistants live inside isolated silos—a browser tab, an IDE sidebar, or a single terminal emulator pane. They have no awareness of the Wayland compositor, cannot orchestrate workspaces, cannot hear a failed build in an adjacent terminal unless you copy-paste the error, and cannot present system-wide approval cards.

---

### 2.4. The Four First-Principles Axioms of ISOLinear

From these failure modes, ISOLinear derives four non-negotiable architectural axioms:

| Axiom | Principle | Concrete OS Realization |
| :--- | :--- | :--- |
| **Axiom I: Pure-Functional Host** | *Mutable state is a liability; the OS must be a pure function of declarative source code.* | NixOS Flake ($\text{Flake}(\text{inputs}) \to \text{Generation}_N$), Disko LUKS2/Btrfs, Stage-1 Initrd ephemeral root wipe (`erase-root.service`), and opt-in `/persist` bind-mounts. |
| **Axiom II: Speculative Quarantine** | *Untrusted code and unverified OS changes must execute in zero-trust sandboxes before touching reality.* | **The Holodeck**: Rootless Bubblewrap (`--unshare-all`) containers, detached Git worktrees (`EphemeralWorktree`), and headless QEMU MicroVMs (`holodeck test-vm`). |
| **Axiom III: Typed Telemetry Bus** | *OS introspection and control must occur over strongly-typed RPC schemas, never fragile CLI scraping.* | **The Sensor Array**: Pure safe-Rust daemon exposing 18 Model Context Protocol (MCP) tools backed by native `zbus` D-Bus proxies and Wayland IPC sockets. |
| **Axiom IV: Ambient Symbiosis & Memory** | *The interface must be an ambient compositor layer backed by an omniscient local black-box recorder.* | **The Ambient HUD & Universal Memory**: Quickshell Wayland Layer-Shell overlay, multi-turn session memory, transactional approval cards, and SQLite FTS5 `timeline.db`. |

---

## 3. Bottom-Up Architectural Anatomy

Each architectural layer in ISOLinear is constructed directly upon the cryptographic and isolation invariants of the layer beneath it:

```
┌────────────────────────────────────────────────────────────────────────┐
│  LAYER 5: Universal Memory & Black-Box Audit Trail (`timeline.db`)     │
│  SQLite WAL + FTS5 + Semantic Recall • D-Bus Failure Watcher • Shell   │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 4: Ambient HUD & Stateful Agent Bridge (`isolinear-agent`)      │
│  Quickshell Wayland Layer-Shell • Multi-Turn Session • Proposal Store  │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 3: The Sensor Array (Structured OS Telemetry & Control Plane)   │
│  MCP JSON-RPC 2.0 Server • Native D-Bus (systemd, NM, UPower, MPRIS)   │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 2: The Holodeck (Speculative Execution & Blast-Radius Control)  │
│  Bubblewrap Namespace Sandbox • Ephemeral Git Worktrees • QEMU MicroVM │
├────────────────────────────────────────────────────────────────────────┤
│  LAYER 1: The Immutable Core (Cryptographic & Functional Substrate)    │
│  Nix Flake • Disko LUKS2/Btrfs • Initrd Ephemeral Root Wipe • Persist  │
└────────────────────────────────────────────────────────────────────────┘
```

### 3.1. Layer 1: The Immutable Core (Cryptographic & Functional Bedrock)
* **Implementation**: [`flake.nix`](file:///home/mike10010100/git/ISOLinear/flake.nix), [`disko.nix`](file:///home/mike10010100/git/ISOLinear/disko.nix), [`modules/core/default.nix`](file:///home/mike10010100/git/ISOLinear/modules/core/default.nix), [`modules/core/impermanence.nix`](file:///home/mike10010100/git/ISOLinear/modules/core/impermanence.nix), [`modules/isolinear.nix`](file:///home/mike10010100/git/ISOLinear/modules/isolinear.nix)
* **Physical Storage Topology**:
  * Partitioned deterministically via Disko into a 2 GiB EFI System Partition (`/boot`) and a LUKS2 container (`cryptroot`) hosting a single Btrfs pool (`label = "ISOLinear"`, `compress=zstd`, `noatime`).
  * Segregated into four subvolumes: `/root` (ephemeral `/` mount), `/persist` (durable state), `/nix` (immutable Nix store), and `/swap` (16 GiB encrypted swapfile alongside `zramSwap`).
* **The Stage-1 Initrd Ephemeral Wipe**:
  * On every boot, after `systemd-cryptsetup@cryptroot.service` unlocks the disk and strictly before `sysroot.mount`, `boot.initrd.systemd.services.erase-root` archives the previous `/root` subvolume to `/old_roots/<timestamp>`, prunes archives older than 14 days, and creates a blank `/root` subvolume.
  * **Consequence**: Any stray file, rogue daemon, or unapproved mutation outside `/persist` is mathematically guaranteed to vanish on reboot.
* **Linear Generational Timeline**:
  * Every system update creates an atomic profile symlink (`/nix/var/nix/profiles/system-*-link`) registered in `systemd-boot` (retaining the last 10 generations), enabling instant rollback.

### 3.2. Layer 2: The Holodeck (Speculative Execution & Simulation Engine)
* **Implementation**: [`pkgs/isolinear-core/src/path.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/isolinear-core/src/path.rs), [`pkgs/holodeck/src/sandbox.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/holodeck/src/sandbox.rs), [`pkgs/holodeck/src/worktree.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/holodeck/src/worktree.rs), [`pkgs/holodeck/src/simulation.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/holodeck/src/simulation.rs)
* **Path Canonicalization & Credential Guard**:
  * [`validate_workspace_path`](file:///home/mike10010100/git/ISOLinear/pkgs/isolinear-core/src/path.rs#L35-L133) resolves symlinks, rejects system roots (`/etc`, `/persist`, `/boot`) and secret directories (`.ssh`, `.gnupg`, `.aws`, `secrets`), and enforces an explicit project directory allowlist (`~/workspace`, `~/src`, `~/git`, `~/projects`, `/tmp`).
* **Rootless Bubblewrap Containers (`holodeck run`)**:
  * Spawns `bwrap --unshare-all --die-with-parent --new-session`, isolating User, PID, IPC, UTS, Cgroup, and Network namespaces (with opt-in `--network`).
  * Scrubs the host environment (`cmd.env_clear()`), synthesizes a minimal `/etc/passwd` (`holodeck:x:1000:1000`), mounts `/nix/store` read-only, and mounts `tmpfs` on `/tmp`, `/run`, and `/var`.
* **Ephemeral Git Worktree Surgery (`--worktree`)**:
  * [`EphemeralWorktree`](file:///home/mike10010100/git/ISOLinear/pkgs/holodeck/src/worktree.rs#L140-L335) provisions a detached Git worktree (`git worktree add --detach`) in `/tmp`, binds it into the Bubblewrap sandbox at `/workspace`, captures the resulting unified diff (`git add -N . && git diff HEAD`) upon completion, and forcefully prunes the worktree on drop.
  * The user's working tree on the host is never touched until they explicitly approve the captured patch.
* **Headless MicroVM System Simulation (`holodeck test-vm`)**:
  * [`simulate_vm`](file:///home/mike10010100/git/ISOLinear/pkgs/holodeck/src/simulation.rs#L172-L315) builds `nixosConfigurations.<target>.config.system.build.vm` and boots it inside headless QEMU (`-nographic -serial stdio`), streaming the serial console to verify `Reached target Multi-User System`, `Reached target Graphical Interface`, and `Startup finished in ...` within a deterministic timeout.

### 3.3. Layer 3: The Sensor Array (Structured Telemetry & Control Bus)
* **Implementation**: [`pkgs/sensor-array/src/mcp/`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/mcp/mod.rs), [`pkgs/sensor-array/src/dbus/`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/dbus/mod.rs), [`pkgs/sensor-array/src/hyprland/mod.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/hyprland/mod.rs), [`pkgs/sensor-array/src/media/mod.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/media/mod.rs), [`pkgs/sensor-array/src/tools/mod.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/tools/mod.rs)
* **MCP JSON-RPC 2.0 Server**:
  * Serves structured telemetry over both `--stdio` (for IDE/CLI MCP clients) and `/run/user/1000/sensor-array.sock` (ambient session socket with `0600` permissions and a 32-connection semaphore).
* **Direct In-Process & Native Bus Integration**:
  * **Systemd (`org.freedesktop.systemd1`)**: Lists units, inspects unit properties (`ActiveState`, `SubState`, `LoadState`), restarts services, and retrieves sanitized journal logs across `system` and `user` scopes.
  * **NetworkManager (`org.freedesktop.NetworkManager`)**: Introspects connectivity state, active interfaces, IPv4 configurations, gateways, VPN tunnels, and wireless access point scans (`SSID`, signal strength, frequency, WPA2/WPA3 security).
  * **UPower (`org.freedesktop.UPower`)**: Queries battery percentages, discharge rates, time-to-empty, and AC line status.
  * **PipeWire & MPRIS (`org.mpris.MediaPlayer2`)**: Reads/sets default sink volume and mute states, enumerates active media players, and dispatches playback controls.
  * **Hyprland IPC**: Queries Wayland workspace and window topologies (`j/workspaces`, `j/clients`) and dispatches compositor commands with strict Lua string escaping.
  * **In-Process Holodeck**: Invokes `holodeck::run_sandbox`, `holodeck::EphemeralWorktree`, and `holodeck::simulate_vm` directly in-process as a Rust library dependency.

### 3.4. Layer 4: The Ambient HUD & Stateful Agent Bridge
* **Implementation**: [`home/modules/desktop/hud/shell.qml`](file:///home/mike10010100/git/ISOLinear/home/modules/desktop/hud/shell.qml), [`pkgs/agent-bridge/src/planner.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/agent-bridge/src/planner.rs), [`pkgs/agent-bridge/src/llm.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/agent-bridge/src/llm.rs), [`pkgs/agent-bridge/src/proposal.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/agent-bridge/src/proposal.rs), [`pkgs/agent-bridge/src/session.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/agent-bridge/src/session.rs), [`pkgs/agent-bridge/src/voice.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/agent-bridge/src/voice.rs)
* **Diegetic Wayland Layer-Shell HUD**:
  * Rendered via Quickshell (`WlrLayer.Overlay`) in Abyssal Void (`#0a0b10`) with Isolinear Cyan (`#00e5ff`) borders and Subspace Violet (`#a371f7`) reasoning streams.
  * Summoned instantaneously with `SUPER + Space` or `SUPER + C` (voice toggle).
* **Dual-Engine Cognitive Orchestrator**:
  * Connects to streaming Ollama (`/api/chat`) or OpenAI-compatible (`/v1/chat/completions`) endpoints for autonomous multi-turn tool execution (`MAX_LLM_TURNS = 5`), with seamless fallback to the deterministic heuristic engine when offline.
  * Exposes both Sensor Array MCP tools and client-side proposal synthesis (`propose_action_card`) so both LLM and heuristic modes can emit interactive HUD verification cards.
* **Stateful Multi-Turn Session Memory (`SessionStore`)**:
  * Persists conversation turns, active subject context (`last_unit`, `last_repo`), and pending proposal IDs in `~/.local/state/isolinear/session.json` (persisted across reboots via Btrfs impermanence), enabling natural follow-up commands (*"Show me its logs"*, *"Restart it"*, *"Computer, engage"*).
* **Transactional Proposal Store (`ProposalStore`)**:
  * Every `system_proposal` or `diff_inspector` card is backed by a uniquely identified `PendingProposal` persisted under `~/.local/state/isolinear/proposals/` with its exact unified diff, target path, and verification status.

### 3.5. Layer 5: Universal Memory & Omniscient Audit Trail
* **Implementation**: [`pkgs/sensor-array/src/timeline/mod.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/timeline/mod.rs), [`pkgs/sensor-array/src/watcher.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/watcher.rs), [`home/modules/default.nix`](file:///home/mike10010100/git/ISOLinear/home/modules/default.nix)
* **Local SQLite WAL + FTS5 + Semantic Recall**:
  * Stored durably at `/persist/var/lib/isolinear/timeline.db` (falling back to `~/.local/share/isolinear/timeline.db`), automatically pruned to 10,000 rows.
  * Combines SQLite FTS5 full-text indexing with BM25 ranking and 10 domain intent expansion rules ([`semantic.rs`](file:///home/mike10010100/git/ISOLinear/pkgs/sensor-array/src/timeline/semantic.rs)).
* **Three-Pronged Omniscient Ingestion**:
  1. **Auditable MCP Action Logging**: Discrete mutating and sandbox tool executions in `ToolRegistry::call_tool` (`is_audit_worthy_tool`) are automatically logged with latency (`duration_ms`), arguments, status, and truncated output excerpts, while high-frequency read-only telemetry polls are excluded.
  2. **Background D-Bus Systemd Failure Watcher**: `sensor-array` continuously monitors system and user systemd units in the background, automatically recording any service that transitions into a `failed` state into `timeline.db`.
  3. **Ambient Shell Command Failure Hook**: A lightweight, non-blocking Bash `PROMPT_COMMAND` hook in Home-Manager automatically dispatches `isolinear-agent record-shell-failure` in the background whenever an interactive terminal command exits non-zero (excluding `Ctrl+C` SIGINT `130` or when `ISOLINEAR_NO_RECORD=1` is set).

---

## 4. Core Human-Computer Interaction Loops

### Loop 1: Ambient Introspection & Level-1 Diagnostics
```
[Human presses SUPER + Space] ──► HUD Overlay Opens Instantly
[Human: "Computer, why did my build fail?"]
       │
       ▼
[AgentOrchestrator] ──► Queries Layer 5 `timeline_query` (FTS5 + Semantic Recall)
       │                Finds recent shell failure (`cargo build`, exit 101)
       │                and/or failed systemd unit from background watcher
       ▼
[HUD Viewport] ──► Streams Subspace Violet reasoning + Diagnostic Timeline Table
```

### Loop 2: Speculative System Evolution (Scenario A)
```
[Human: "Computer, enable local Ollama service with ROCm acceleration"]
       │
       ▼
[Holodeck Worktree & Simulation]
  ├─► Synthesizes unified Nix configuration patch (+services.ollama.enable = true)
  ├─► Executes pre-flight MicroVM validation (`holodeck_test_vm`)
  └─► Persists verified `PendingProposal` in `$XDG_RUNTIME_DIR/isolinear/proposals/`
       │
       ▼
[HUD System Proposal Card]
  ├─► Displays unified Nix diff + MicroVM boot time & status (`PASSED`)
  └─► Human clicks [Apply to Bare Metal] (or says "Computer, engage")
       │
       ▼
[Transactional Apply (`isolinear-agent apply`)]
  ├─► Records pre-change generation symlink (`/nix/var/nix/profiles/system`)
  ├─► Applies verified Nix patch to target flake worktree
  ├─► Invokes `pkexec nixos-rebuild switch` (when running on target host)
  └─► Logs `audit_milestone` with rollback generation to `timeline.db`
```

### Loop 3: Zero-Pollution Code Surgery (Scenario B)
```
[Human: "Computer, test this repo in a disposable workspace and fix the memory leak"]
       │
       ▼
[Holodeck EphemeralWorktree + Bubblewrap]
  ├─► `git worktree add --detach /tmp/holodeck-worktree-...`
  ├─► Runs build/tests inside `bwrap --unshare-all` (host $HOME unexposed)
  ├─► Captures real `git diff HEAD` patch before pruning worktree
  └─► Persists `PendingProposal` (`diff_inspector`) with target repository path
       │
       ▼
[HUD Diff Inspector Card]
  ├─► Renders unified diff + verification badge (`VERIFIED`)
  └─► Human clicks [Apply Patch to Host Worktree]
       │
       ▼
[Transactional Patch Application]
  ├─► Validates patch via `git -C <repo> apply --check`
  ├─► Applies patch cleanly via `git -C <repo> apply`
  └─► Logs `apply_git_patch` audit event to `timeline.db`
```

### Loop 4: Toggle Push-to-Talk Voice Interface (`SUPER + C`)
```
[Press SUPER + C (1st press)]
  ├─► Opens HUD immediately in `LISTENING` state (pulsing Isolinear Cyan banner)
  └─► Spawns PipeWire `pw-record` (16kHz mono PCM WAV) with PID lockfile
       │
[Speak command: "Check network status and active VPN tunnels"]
       │
[Press SUPER + C again (or click Transmit / press Enter)]
  ├─► Sends SIGINT to active `pw-record` PID immediately (or gracefully on 15s timeout)
  ├─► Transcribes audio locally via `whisper-cli` + GGML weights
  └─► Submits transcribed prompt directly into the HUD execution pipeline
```

### Loop 5: Multi-Turn Conversational Continuity
```
Turn 1: "Check status of sensor-array.service"
  └─► SessionStore records `last_unit = "sensor-array.service"` and assistant response
Turn 2: "Show me its logs" (or "Restart it")
  └─► Resolves pronoun "it/its" to `sensor-array.service` from SessionStore
Turn 3: "Computer, engage" (after a proposal card is emitted)
  └─► Resolves to the active `PendingProposal` in SessionStore and executes apply
```

### Loop 6: Proactive "Yellow Alert" Self-Diagnosis (`v0.3.0`)
```
[Background Watcher (`watcher.rs`)] ──► Detects systemd unit entering `failed` state
  ├─► Automatically captures recent journal logs (`fetch_recent_unit_logs`)
  ├─► Synthesizes root-cause hypothesis (`diagnose_unit_failure`)
  └─► Records `service_failure` with `alert_level: "yellow"` in `timeline.db`
       │
       ▼
[Quickshell Top Bar (`shell.qml`)] ──► Pulsing Amber `⚠ YELLOW ALERT` Pill Appears
  └─► Human clicks pill or says "Computer, status report" (`isolinear-agent triage`)
       │
       ▼
[HUD Yellow Alert Diagnostic Card] ──► Human says "Computer, engage"
  └─► Dispatches D-Bus `systemd_restart_unit`, records `service_recovery`, clears alert
```

### Loop 7: Instantaneous Time-Travel / Undo Engine (`v0.4.0`)
```
[Any Approved Proposal Executed (`apply_git_patch` / `apply_system_change` / `restart_systemd_unit`)]
  └─► Appends reversible `ExecutionLedgerEntry` to `$XDG_RUNTIME_DIR/isolinear/proposals/ledger/`
       │
       ▼
[Human says "Computer, undo that" / clicks `[ ↺ UNDO ]` in HUD / runs `isolinear-agent undo`]
  ├─► Pops most recent active `ExecutionLedgerEntry` in LIFO order
  ├─► Reverses unified diff via `git -C <repo> apply -R` or restores pre-apply file snapshot
  ├─► Marks ledger entry as `reverted_at` and updates `latest_active.json`
  └─► Records `audit_rollback` event in `timeline.db` (searchable via semantic "undo" / "rollback")
```

### Loop 8: Live Ephemeral Environment Synthesis (`v0.5.0`)
```
[Human says "Computer, spin up a holodeck with python3, jq, and ripgrep"]
  ├─► Validates package identifiers & synthesizes declarative `shell.nix` (`holodeck::synth`)
  ├─► Resolves `/nix/store/.../bin` paths and verifies execution inside `bwrap` (`holodeck_synthesize`)
  └─► Stages `PendingProposal` (`save_synthesized_env`) without mutating host workspace
       │
       ▼
[Human says "Computer, engage" / clicks `[Save shell.nix to Workspace]`]
  ├─► Writes verified `shell.nix` to target workspace & snapshots prior state in Execution Ledger
  └─► Reversible at any time via `"Computer, undo that"` (`isolinear-agent undo`)
```

---

## 5. Summary of Architectural Invariants

1. **Zero Unverified Host Mutation**: Neither code patches nor NixOS configuration proposals touch the host working tree or `/etc/nixos` until they are staged in a `PendingProposal` and explicitly approved by the human operator.
2. **Complete Auditability & Reversibility**: Every MCP tool invocation, background service failure, failed terminal command, approved proposal, and Time-Travel rollback (`isolinear-agent undo`) is permanently recorded in `timeline.db`.
3. **Resilient Degradation**: Every subsystem degrades gracefully—if the local LLM server is offline, `AgentOrchestrator` falls back to deterministic heuristics; if `pkexec` or hardware D-Bus services are absent in a headless container, tools return structured diagnostics without panicking.
4. **Memory-Safe Daemon Engineering**: All four Rust crates (`isolinear-core`, `holodeck`, `sensor-array`, `agent-bridge`) strictly enforce `#![forbid(unsafe_code)]` and `#![deny(clippy::all, clippy::pedantic, clippy::nursery, clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
