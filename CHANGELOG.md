# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.10.0] - 2026-12-23

### Added

- **Proactive Self-Healing Standing Orders (`pkgs/sensor-array/src/orders.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Added `OrderAction::TriagePrompt` (`title`, `prompt`, bounded `max_turns` clamped to `1..=6`, default `4`) to durable Standing Orders.
  - When a Standing Order condition fires outside its cooldown window, `sensor-array` dispatches a desktop notification and spawns a bounded, non-blocking read-only `isolinear-agent run` diagnosis with an explicit safety policy instructing the Ship's Computer to investigate via read-only sensors and stage a reversible operator Approval Card via `propose_action_card` — never mutating host state or restarting units without operator consent.
- **Live Community Isolinear Chip Gallery (`pkgs/isolinear-core/src/chips.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/main.rs`, `home/modules/desktop/hud/shell.qml`)**:
  - Added `ChipGalleryEntry`, `DEFAULT_COMMUNITY_CHIP_INDEX_URL`, atomic index caching (`$XDG_CACHE_HOME/isolinear/chip-index.json`), and `merge_chip_gallery()` unifying installed chips, local registries (`/etc/isolinear/chips`), and live community `chips/index.json` entries with graceful offline fallback.
  - Upgraded `chip_search` with `include_remote` and `index_url`, and added `isolinear-agent chips [--query --kind --remote --install --verify --remove --json]`.
  - Added a clickable **`⬡ CHIPS`** header pill, `toggleChipDrawer` IPC handler, and inline **Live Isolinear Chip Gallery Drawer** inside the Quickshell Ambient HUD displaying kind badges, `INSTALLED` and `✓ VERIFIED` / `⚠ UNVERIFIED` Holodeck status badges, live filter search, community sync (`🌐 SYNC COMMUNITY`), and one-click `↓ INSTALL`, `▶ ACTIVATE`, `✓ VERIFY`, and `✕` remove buttons.

### Fixed

- **Standing Order `isolinear-agent` PATH Resolution (`modules/sensor-array/default.nix`)**: Added `agent-bridge` (`isolinear-agent`) to `systemd.user.services.sensor-array.path` so background Standing Orders invoking `triage_prompt` and `speak` actions resolve `isolinear-agent` reliably under systemd user sessions.

## [1.9.0] - 2026-12-23

### Added

- **Multi-Panel Pinned Dynamic Canvas (`pkgs/sensor-array/src/canvas/mod.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/hmi.rs`, `home/modules/desktop/hud/shell.qml`)**:
  - Upgraded `CanvasManager` to persist up to 3 simultaneously pinned live QML panels (`pinned.json`), panel-bound structured `canvasData` JSON sidecars (`<id>.data.json`, max 256 KiB), and protected cache-busted `live_qml_path` staging directories (active/pinned directories are never pruned).
  - Added 3 new MCP tools (`canvas_pin`, `canvas_focus`, `canvas_open_file` — **65 built-in MCP tools total**), enhanced `canvas_render_qml` with `data`, `pin`, and the built-in `data_inspector` template, and allowlisted `canvas_pin` and `canvas_focus` in Barkley HMI (`ALLOWED_HMI_TOOLS` + `hmiBridge.pinPanel` / `focusPanel`).
  - Upgraded the Quickshell Wayland Dynamic Canvas into a **Multi-Panel Pinned Dock** featuring clickable panel tabs, active `📌 PIN` / `UNPIN` toggles, side-by-side 2-panel and 3-panel split viewports, and zero-subprocess `liveTelemetry` + `hmiBridge` + `canvasData` injection per slot.
- **Data-Bound "Magic File Opening" (`pkgs/isolinear-core/src/opener.rs`, `pkgs/sensor-array/src/canvas/templates.rs`, `pkgs/agent-bridge/src/{opener.rs,bin/isolinear-open.rs,main.rs,planner.rs}`)**:
  - Added pure-Rust bounded structured inspection (`inspect_structured_file`, max 256 KiB, zero code execution on untrusted downloads, strict `validate_workspace_path` secret rejection) supporting RFC-4180 CSV/TSV with automatic numeric min/avg/max metrics, JSON/JSONL record tables, Markdown/log/text summaries, and binary hex-header + Nixpkgs metadata cards.
  - Added the reactive LCARS `data_inspector` QML template (`TABLE VIEW` / `RAW PREVIEW` toggle, metric cards strip, Holodeck `◈ SAFE PARSE` shield, one-click `📌 PIN` and `◈ REPORT`).
  - Extended `intent_open_file` with `render_canvas` + `pin` and added `--canvas` / `--pin` CLI flags to `isolinear-open` and `isolinear-agent open`.

## [1.8.1] - 2026-12-23

### Added

- **Native ARM64 Raspberry Pi 4 SD Image Pipeline (`.github/workflows/pi4-sd-image.yml`, `hosts/pi4/default.nix`, `flake.nix`)**:
  - Added a native `ubuntu-24.04-arm` GitHub Actions workflow that builds `.#packages.aarch64-linux.pi4-sd-image` on ARM64 hardware, verifies `zstd -t` integrity and partition layout (`sfdisk -l`), computes `SHA256SUMS`, uploads downloadable artifacts, and optionally attaches `isolinear-pi4-sd.img.zst` to GitHub Releases.
  - Enabled `services.greetd.settings.initial_session` on `hosts/pi4/default.nix` so a freshly flashed Pi 4 Bridge Console plugged into HDMI boots straight into Hyprland + Quickshell Ambient HUD with the `v1.8.0` live Neural Engine setup banner.

### Fixed

- **Clean `pi4-sd` Flake Evaluation (`flake.nix`)**: Migrated deprecated `sdImage.imageBaseName` to `image.baseName` for warning-free `aarch64-linux` SD image evaluation.

## [1.8.0] - 2026-12-23

### Added

- **First-Boot LLM Onboarding & Live Model/Provider Switcher (`pkgs/isolinear-core/src/llm_config.rs`, `pkgs/agent-bridge/src/{llm.rs,main.rs,planner.rs}`, `pkgs/sensor-array/src/tools/mod.rs`, `home/modules/desktop/hud/shell.qml`)**:
  - Added atomic persistent neural-engine configuration in `$XDG_CONFIG_HOME/isolinear/llm.json` (`ISOLINEAR_LLM_CONFIG`) with strict secret separation (`0600` sibling `llm.secret`, never serialized into `llm.json` or MCP responses). Persisted selections override static NixOS session defaults immediately with zero Quickshell restarts.
  - Added live model discovery (`LlmClient::list_models`) across Ollama (`/api/tags`), OpenAI-compatible (`/v1/models`), Anthropic, and Gemini (`/v1beta/models`), exposed via `isolinear-agent llm-status --json`, `isolinear-agent llm [--provider --endpoint --model --api-key --models --reset --json]`, and 3 new MCP tools (`llm_get_config`, `llm_set_config`, `llm_list_models` — **62 built-in MCP tools**).
  - Added a clickable live model status pill (`● provider // model` / `SETUP LLM`), inline **Provider & Model Switcher Drawer** (with live `[ ↻ PROBE MODELS ]`, clickable model chips, masked API key field, and `[ ✓ SAVE & CONNECT ]`), and guided offline onboarding banner in Quickshell (`home/modules/desktop/hud/shell.qml`).

### Fixed

- **Universal `python3` Availability for Sandboxed `mcp_tool` Chips (`modules/isolinear.nix`)**: Moved `pkgs.python3` into the unified `modules/isolinear.nix` system package set so all targets (`workstation`, `vm`, `vm-image`, `pi4`, `iso`) ship `/run/current-system/sw/bin/python3` inside Bubblewrap Holodeck sandboxes.
- **Standing Order Callout Top-Bar Clearance (`pkgs/sensor-array/src/orders.rs`)**: Shifted `OrderAction::CanvasAnnotate` default vertical placement from `y: 54` to `y: 84` so the callout badge clears the 34px top status bar cleanly.

## [1.7.0] - 2026-12-15

### Added

- **Standing Orders & Verifier-Gated Autonomous Background Watchers (`pkgs/sensor-array/src/orders.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/sensor-array/src/main.rs`)**:
  - Added durable Standing Orders persisted atomically in `$XDG_STATE_HOME/isolinear/orders.json` (`ISOLINEAR_ORDERS_FILE`), allowing the Ship's Computer to watch any allowlisted read-only OS sensor tool (`system_get_health`, `network_get_status`, `power_get_status`, `systemd_list_units`, `systemd_get_unit_status`, `audio_get_status`, `display_get_brightness`, `bluetooth_get_status`, `hyprland_get_*`, `timeline_query`, `theme_get`, `canvas_list_panels`) **or any runtime-verified dynamic `mcp_tool` Isolinear Chip** while strictly rejecting mutating/privileged tools (`holodeck_exec`, `input_act`, `system_session_control`, etc.).
  - Added six deterministic trigger predicates (`contains`, `not_contains`, `json_number_gt`, `json_number_lt`, `json_array_non_empty`, `is_error` with dot/array-index JSON path traversal), four bounded actions (`notify`, `canvas_annotate`, `speak`, `record_alert`), cooldown suppression, and canonical SHA-256 verifier check digests recorded into `timeline.db`.
  - Added 5 MCP tools (`orders_create`, `orders_list`, `orders_run_now`, `orders_toggle`, `orders_delete` — 59 built-in tools total) and a lightweight 5s Tokio background scheduler inside `sensor-array` daemon mode (zero LLM tokens spent on background polling).
- **Standing Orders CLI, Planner Guidance & Ambient HUD Pill (`pkgs/agent-bridge/src/{main.rs,telemetry.rs,planner.rs}`, `home/modules/desktop/hud/shell.qml`)**:
  - Added `isolinear-agent orders [--list | --run <id> | --enable <id> | --disable <id> | --delete <id> | --json]`.
  - Extended `HudTelemetry` and `liveTelemetry` with `active_orders` / `triggered_orders` (`activeOrders` / `triggeredOrders`) and added a subtle clickable `◎ ORDERS: N` top-bar pill in Quickshell (turning amber with trigger count when any Standing Order fires or errors).
  - Updated `planner.rs` LLM prompt and offline heuristic fallback so operators can author, inspect, trigger, pause, and delete Standing Orders in natural language.

## [1.6.0] - 2026-12-15

### Added

- **Dynamic Verifier-Gated `mcp_tool` Isolinear Chips — Runtime Self-Extending Sensor Array (`pkgs/isolinear-core/src/chips.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/planner.rs`, `pkgs/agent-bridge/src/bin/isolinear-chip.rs`)**:
  - Extended Isolinear Chips with `ChipKind::McpTool` (`"mcp_tool"`), JSON sidecar `tool.json` (`McpToolDescriptor` defining `tool_name`, `description`, JSON `input_schema`, `"sh"`/`"python3"` sandbox runtime, `allow_network` defaulting to `false`, bounded `timeout_secs`, and deterministic `verifier_args` / `verifier_expect_json` / `verifier_expect_substring` assertions), and reserved built-in tool prefix protection (`validate_mcp_tool_name`).
  - Added unforgeable cryptographic `VerifierMark` (`verifier_mark.json`) binding `chip_id`, `tool_name`, entrypoint SHA-256, `tool.json` SHA-256, exit code `0`, and timestamp via canonical SHA-256 `mark_digest`. Untrusted `chip_create` and `chip_install` flows strip any pre-existing mark; only `sensor-array`'s deterministic Holodeck verifier (`chip_verify`) can stamp it.
  - Added `chip_verify` and `chip_remove` MCP tools (54 built-in tools) and `isolinear-chip verify` / `isolinear-chip remove` CLI commands.
  - Dynamically merged all installed, currently `runtime_verified` `mcp_tool` chips into `ToolRegistry::list_tools()` and dispatched them in `ToolRegistry::call_tool()` inside hermetic, offline-by-default Bubblewrap Holodeck sandboxes with zero-TOCTOU in-memory SHA-256 + `VerifierMark` re-verification and automatic `timeline.db` auditing. Tampering with 1 byte of `tool.sh` or `tool.json` immediately drops the tool from `tools/list` and rejects execution.
  - Upgraded `AgentOrchestrator::execute_with_llm` to live-refresh MCP tool schemas mid-turn after `chip_verify` / `chip_remove` so LLMs can invent, verify, and immediately invoke a brand-new dynamic MCP tool in a single prompt.
  - Added starter `mcp_tool` chip [`chips/disk-usage-analyzer/`](./chips/disk-usage-analyzer/) to the official registry index (`chips/index.json`) and included `python3` in the NixOS baseline toolchain (`modules/core/default.nix`) so both `sh` and `python3` sandboxed tool chips work out of the box.

## [1.5.1] - 2026-12-15

### Fixed

- **Explicit CamelCase `liveTelemetry` & `hmiBridge` Contract for All LLM Providers (`pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Documented every exact camelCase property name and unit exposed on `liveTelemetry` (`cpuLoad`, `memUsedPct`, `memUsedMb`, `memTotalMb`, `maxTempC`, `uptimeSecs`, `battery`, `acOnline`, `audioVol`, `audioMuted`, `brightness`, `btConnected`, `workspace`, `netState`, `netIface`, `netIp`, `alertLevel`, `alertSummary`, `failedUnits`, `clockTime`, `themeAccent`, `themeBg`, `themeSurface`, `themeText`, `themeMuted`) and every `hmiBridge` property/method directly in both the `canvas_render_qml` MCP tool schema and the Agent Bridge system prompt so any LLM provider (Ollama/Gemma/Qwen, OpenAI, Anthropic, Gemini, or external MCP clients) binds live reactive QML telemetry accurately without guessing snake_case names.
  - Added a regression unit test (`test_canvas_render_qml_schema_documents_exact_live_telemetry_and_hmi_keys`) verifying all contract keys stay advertised in the schema.

## [1.5.0] - 2026-12-14

### Added

- **Raspberry Pi 4 Bare-Metal Flashable SD Card Target (`flake.nix`, `hosts/pi4/default.nix`)**:
  - Added `nixosConfigurations.pi4-sd` extending `hosts/pi4` with `nixpkgs/nixos/modules/installer/sd-card/sd-image-aarch64.nix` (`sdImage.compressImage = true`, `isolinear-pi4-sd`) and exposed `packages.aarch64-linux.pi4-sd-image` while keeping `nixosConfigurations.pi4` clean for live `nixos-rebuild switch --flake .#pi4` updates.
  - Enabled lightweight offline `espeak-ng` TTS (`speech.ttsEnable = lib.mkDefault true`) and added `ydotool` group membership on the Pi 4 operator account.
- **Turnkey Persistent UEFI KVM / Libvirt QCOW2 Appliance Image (`hosts/vm-image/default.nix`, `flake.nix`, `README.md`)**:
  - Added `nixosConfigurations.vm-image` and `packages.x86_64-linux.vm-image` using NixOS's built-in `virtualisation/disk-image.nix` (`format = "qcow2"`, `efiSupport = true`, `boot.growPartition = true`, `autoResize = true`) and `profiles/qemu-guest.nix`.
  - Preconfigured with `services.qemuGuest.enable = true`, `services.openssh`, VirtIO Wayland KMS smoothness (`AQ_NO_MODIFIERS=1`, `initcall_blacklist=simpledrm_platform_driver_init`), `greetd` auto-login directly into Hyprland + Quickshell Ambient HUD, and `/etc/gitconfig` `safe.directory` entries.

## [1.4.0] - 2026-12-14

### Added

- **Offline Ship's Computer Voice Synthesis & Mid-Flight Interruption (`pkgs/agent-bridge/src/voice.rs`, `pkgs/agent-bridge/src/main.rs`, `modules/isolinear.nix`, `hosts/workstation/default.nix`)**:
  - Added `isolinear-agent speak --text <prose> [--model <onnx>] [--rate <wpm>] [--no-play] [--output-wav <path>] [--stop] [--json]` with automatic markdown/code-fence stripping (`sanitize_text_for_speech`), offline neural `piper-tts` ONNX auto-detection, and lightweight `espeak-ng` WAV synthesis + PipeWire (`pw-play`) / ALSA (`aplay`) playback.
  - Added PID-tracked instant TTS interruption (`stop_active_tts`) triggered automatically on voice barge-in, new HUD prompts, `Esc`, `[■ ABORT]`, or `isolinear-agent speak --stop` / `voice --stop`.
  - Added declarative NixOS options `isolinear.services.agent-bridge.speech.{ttsEnable,ttsBackend,ttsPackage,ttsModelPath,ttsAutoSpeak,wakeWord}` (enabling lightweight offline `espeak-ng` TTS by default on `workstation`/`vm` while keeping `piper` opt-in).
- **Hands-Free PipeWire VAD & Optional `"Computer"` Wake-Word Mode (`pkgs/agent-bridge/src/voice.rs`, `home/modules/desktop/hud/shell.qml`)**:
  - Added pure-Rust RIFF/WAVE 16-bit PCM parsing and normalized RMS Voice Activity Detection (`compute_wav_rms_i16`, `write_pcm16_wav`, `extract_wake_word_command`) plus `isolinear-agent voice --listen [--wake-word computer] [--threshold 0.025]` with automatic TTS barge-in on speech onset and ambient speech gating.
  - Added interactive **`[ 🔊 VOICE: ON/OFF ]`** / **`[ ■ SPEAKING ]`** and **`[ 🎙 HANDS-FREE ]`** toggle pills in the Quickshell Ambient HUD header, live top-bar speaking/hands-free status indicators, and `setSpeaking` / `setHandsFree` / `toggleVoiceReply` IPC handlers.

## [1.3.0] - 2026-12-14

### Added

- **Interactive "Barkley HMI" Canvas Action Bridge (`pkgs/agent-bridge/src/hmi.rs`, `pkgs/agent-bridge/src/main.rs`, `home/modules/desktop/hud/shell.qml`)**:
  - Added `isolinear-agent canvas-act --tool <name> --args '<json>'` backed by a strict policy allowlist (`ALLOWED_HMI_TOOLS`) permitting Dynamic QML Canvas panels to invoke safe, reversible OS-control dials (`audio_set_volume`, `media_control`, `display_set_brightness`, `bluetooth_control`, `theme_set`, `canvas_*`, non-`exec` `hyprland_dispatch`, `notify_send`, `systemd_restart_unit`, and lock-only `system_session_control`) while rejecting `holodeck_exec`, `input_act`, `fs_read`, `chip_install`, `os_validate_adaptive_module`, `exec`, and destructive power actions.
  - Added a queued `QtObject` (`hmiBridge`) and `canvasActProc` runner in Quickshell (`home/modules/desktop/hud/shell.qml`) injected alongside `liveTelemetry` into every loaded Dynamic QML Canvas panel (`setVolume`, `toggleMute`, `setBrightness`, `media`, `setTheme`, `switchWorkspace`, `toggleBluetooth`, `lockScreen`, `notify`, `callTool`), with automatic live theme/telemetry refresh, Execution Ledger tracking, and `timeline.db` auditing on every interaction.
- **Interactive Barkley HMI Templates & Starter Chip (`pkgs/sensor-array/src/canvas/templates.rs`, `pkgs/sensor-array/src/tools/mod.rs`, `pkgs/agent-bridge/src/planner.rs`, `chips/bridge-control-console/`)**:
  - Added built-in `control_console` ("Barkley Bridge Control Console") and `streaming_console` ("Broadcast & Media Studio Console") QML templates wired directly to `hmiBridge` and `liveTelemetry`, exposed in the `canvas_render_qml` schema, LLM system prompt, and heuristic planner.
  - Added the `bridge-control-console` starter Isolinear Chip (`chips/bridge-control-console/{panel.qml,chip.toml,flake.nix}`) with SHA-256 integrity verification and registered it in `chips/index.json`.

## [1.2.0] - 2026-12-14

### Added

- **Privacy-Gated Wayland Screen Vision & Multimodal LLM Support (`pkgs/sensor-array/src/vision.rs`, `pkgs/agent-bridge/src/llm.rs`, `pkgs/agent-bridge/src/planner.rs`)**:
  - Added the `screen_capture` MCP tool capturing the live Wayland screen, active Hyprland window, or explicit pixel region via `grim` into ephemeral RAM-backed `$XDG_RUNTIME_DIR/isolinear/vision/` with pure-Rust PNG `IHDR` dimension parsing and RFC 4648 Base64 encoding.
  - Enforced strict Layer 2 privacy guardrails blocking screen capture (and GUI input) whenever `hyprlock` is active or a protected credential/Polkit/password-manager/private-browsing window (`keepassxc`, `1password`, `bitwarden`, `pinentry`, `hyprpolkitagent`, etc.) is focused.
  - Upgraded `ChatMessage` and all four LLM provider formatters (**Ollama**, **OpenAI**, **Anthropic**, and **Gemini**) to pass captured PNG frames natively as multimodal vision inputs while redacting raw base64 payloads from text transcripts and HUD NDJSON lines.
- **Click-Through Live On-Screen LCARS Visual Annotations (`pkgs/sensor-array/src/canvas/mod.rs`, `home/modules/desktop/hud/shell.qml`, `pkgs/agent-bridge/src/main.rs`)**:
  - Added `canvas_annotate` and `canvas_clear_annotations` MCP tools supporting `box`, `callout`, `arrow`, and `spotlight` overlays with configurable auto-expiry TTLs.
  - Added a fullscreen input-transparent (`mask: Region {}`) Quickshell overlay window rendering glowing callout boxes, directional arrows, spotlights, and bottom guidance banners directly over running Wayland applications without blocking clicks, backed by `isolinear-agent annotations`.
- **Opt-In Wayland GUI Input Fallback with Emergency Kill-Switch (`pkgs/sensor-array/src/input.rs`, `modules/desktop/default.nix`, `modules/sensor-array/default.nix`, `home/modules/desktop/hyprland.nix`)**:
  - Added `input_act` (`move`, `click`, `type`, `key`, `scroll`), `input_abort`, and `input_resume` MCP tools (52 MCP tools total) using closed-loop Hyprland `j/cursorpos` + `ydotool` positioning, strict evdev key allowlists, control-character rejection, credential/lockscreen blocking, and full `timeline.db` auditing.
  - Enabled `programs.ydotool` + `grim`/`wtype`/`ydotool` in `sensor-array`'s systemd path and bound **`SUPER + SHIFT + Escape`** to `isolinear-agent input-abort` as a hardware emergency kill-switch that immediately halts GUI automation and clears active annotations.

## [1.1.2] - 2026-12-13

### Fixed

- **CI Auto-Release Trigger & FlakeHub Login Noise (`.github/workflows/ci.yml`)**:
  - Updated the `release` job `if:` condition to evaluate explicitly with `always() && !cancelled() && needs.quality-gate.result == 'success' && needs.nix-flake-gate.result == 'success'` so GitHub Actions' transitive `skipped` propagation from `version-bump-check` on `push` to `main` never skips `Auto-Create GitHub Release`.
  - Configured `DeterminateSystems/magic-nix-cache-action@v15` with `use-gha-cache: true` and `use-flakehub: false` (and removed unused `id-token: write` on `nix-flake-gate`), eliminating FlakeHub OIDC login warning annotations while keeping GitHub Actions cache uploads active.

## [1.1.1] - 2026-12-10

### Fixed

- **Ambient HUD Auto-Focus, Full Input-Bar Click Area & Global `Esc` (`home/modules/desktop/hud/shell.qml`)**:
  - Automatically focuses `inputField` when `Super+Space` (or IPC) opens the Ambient HUD so typing works immediately without clicking first.
  - Made the entire 44px prompt input bar clickable (`MouseArea` + full-height vertically centered `TextInput`), added global `Keys.onEscapePressed` on `modalCard`, and forced active focus on `screensaverFocusScope` when live screensaver preview opens.
- **Ollama Multi-Turn Tool Calling & Context Window Truncation (`pkgs/agent-bridge/src/llm.rs`)**:
  - Added `LlmClient::format_ollama_messages` so multi-turn `assistant.tool_calls` are serialized with Ollama's required `{"type": "function", "function": {"name", "arguments"}}` structure.
  - Added `options.num_ctx` (`ISOLINEAR_OLLAMA_NUM_CTX`, default `16384`) to Ollama `/api/chat` payloads so ISOLinear's 46 MCP tool schemas (~6k tokens) are never silently truncated by Ollama's 4096-token default (preserving full tool visibility and KV prompt cache reuse across turns), plus configurable `ISOLINEAR_LLM_TIMEOUT_SECS` (default `180s`).
- **Hyprland 0.56.2 Lua `hyprctl dispatch` Syntax for `hypridle` DPMS (`home/modules/desktop/hyprlock.nix`)**:
  - Updated `hypridle` DPMS commands to `hyprctl dispatch 'hl.dsp.dpms("on")'` / `'hl.dsp.dpms("off")'`, fixing Lua dispatch syntax errors on Hyprland 0.56.2.
- **Instant Self-Modifying `nixos-rebuild switch` Without Rust Recompilation (`pkgs/*/default.nix`)**:
  - Scoped `src` in all 4 crate derivations with `lib.fileset.toSource` to `Cargo.toml`, `Cargo.lock`, and `pkgs/` (plus `chips/` for `sensor-array` tests) instead of `lib.cleanSource ../..`, preventing edits in `modules/adaptive/` or `hosts/` from invalidating Rust crate hashes and triggering full rebuilds.
- **Root / `pkexec` Flake Ownership & Pure-Flake Rollback (`modules/core/default.nix`, `pkgs/agent-bridge/src/proposal.rs`)**:
  - Declared `/etc/gitconfig` `safe.directory` entries for operator flake checkouts so `pkexec nixos-rebuild switch --flake /home/iso/git/ISOLinear#...` succeeds cleanly as root, added direct UID-0 invocation + stderr logging in `run_nixos_rebuild_privileged`, and passed `--no-reexec` to `nixos-rebuild switch --rollback` so pure-flake NixOS systems roll back cleanly without requiring legacy `<nixpkgs/nixos>` in `NIX_PATH`.

### Changed

- **CI Pipeline Caching & Fast-Fail Gating (`.github/workflows/ci.yml`)**:
  - Added `DeterminateSystems/nix-installer-action@v23` + `DeterminateSystems/magic-nix-cache-action@v15` to cache `/nix/store` derivations across PR and `main` runs via GitHub Actions cache.
  - Gated `nix-flake-gate` behind `needs: [version-bump-check, quality-gate]` (while still running on `push` to `main` where `version-bump-check` is skipped) and skipped heavy Nix builds on `dependabot[bot]` PRs.

## [1.1.0] - 2026-12-07

### Added

- **Wayland-Sandboxed GUI Smart Intent Opener (`pkgs/holodeck`, `pkgs/agent-bridge`, `pkgs/isolinear-core`)**:
  - Added `SandboxConfig.allow_wayland` and `holodeck::spawn_sandbox_detached` in `pkgs/holodeck/src/sandbox.rs` to forward ONLY the single active `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY` socket, `/dev/dri`, `/etc/fonts`, and a synthetic `/etc/machine-id` into offline `--unshare-all` Bubblewrap containers (blocking network, host credentials, and other runtime sockets).
  - Upgraded `isolinear-open` (`pkgs/agent-bridge/src/opener.rs`) to open untrusted GUI downloads (e.g. HTML/PDF/documents) inside a real native Wayland Bubblewrap window (`execution_mode: "holodeck_wayland_gui"`) and emit desktop notification toasts with permanent-promotion hints.
- **Live Reactive Telemetry Bridge into Dynamic QML Canvas (`pkgs/agent-bridge`, `pkgs/sensor-array`, `home/modules/desktop/hud/shell.qml`, `chips/warp-core-monitor/`)**:
  - Extended `isolinear-agent telemetry` (`HudTelemetry`) with live `system_get_health` metrics (`cpu_load_1m`, `mem_used_percent`, `mem_used_mb`, `mem_total_mb`, `max_temp_c`, `uptime_secs`).
  - Added reactive `liveTelemetry` injection in `shell.qml` into both `dynamicCanvasLoader` and `screensaverLoader`, and upgraded `system_schematic` and the `warp-core-monitor` starter chip to render real live host CPU load, RAM usage, thermals, and network telemetry.
- **Idle Screensaver & Live Theme-Aware Lockscreen (`home/modules/desktop/hyprlock.nix`, `pkgs/sensor-array/src/canvas/mod.rs`)**:
  - Wired a 180-second `hypridle` listener to activate/dismiss the live Quickshell screensaver automatically on idle.
  - Synced `~/.config/isolinear/hyprlock-theme.conf` live from `CanvasManager::set_theme` and `canvas_undo` so `hyprlock` dynamically inherits the active ISOLinear theme palette.
- **Remote Git/GitHub Chip Install & Registry Index (`pkgs/isolinear-core/src/chips.rs`, `pkgs/agent-bridge/src/bin/isolinear-chip.rs`, `chips/index.json`)**:
  - Added `parse_remote_chip_ref` and `ChipManager::install_remote_chip` supporting `github:<owner>/<repo>[/<subpath>][#<chip>]`, `https://...`, and `git+file://...` with isolated shallow staging, payload validation, and SHA-256 verification.
  - Added `ChipRegistryIndex` / `chips/index.json` and `--index-url` / `ISOLINEAR_CHIP_INDEX_URL` remote registry search in `isolinear-chip`.

### Fixed

- **Live Quickshell Hot-Reload & Qt6 Cache-Busting (`modules/sensor-array/default.nix`, `pkgs/sensor-array/src/canvas/mod.rs`, `home/modules/desktop/`)**:
  - Added `pkgs.quickshell` to `systemd.user.services.sensor-array.path` (previously missing from the systemd service `PATH`, causing silent `ENOENT` on live canvas/theme/screensaver reload IPC) and switched Quickshell IPC calls to `quickshell ipc --any-display call hud ...` plus an `openHud()` alias avoiding CLI11's `show` subcommand collision.
  - Staged live QML panels and screensavers into fresh revision subdirectories (`live/panel_<rev>/Panel.qml`, `live/saver_<rev>/Screensaver.qml`) with clean `file://` URLs so Qt6's `QQmlTypeLoader` directory cache never rejects consecutive hot-loaded panels with `File name case mismatch`, and ensured `"Computer, undo that"` closes active screensaver previews cleanly.
- **Self-Modifying NixOS Module Staging & Host Detection (`pkgs/agent-bridge/src/proposal.rs`)**:
  - Added `format_adaptive_nix_module` so full NixOS modules (`{ pkgs, ... }: { ... }`) are written verbatim without double-wrapping while bare attribute snippets are wrapped with `{ pkgs, ... }:`, defaulted staged modules into auto-imported `modules/adaptive/`, automatically staged/unstaged them with `git add` / `git rm --cached`, and added `resolve_flake_host_target` (`#pi4` on Raspberry Pi 4, `#workstation` on x86_64, or `$ISOLINEAR_FLAKE_HOST`).
- **Real KVM Boot Verification in `holodeck test-vm` (`pkgs/holodeck/src/simulation.rs`)**:
  - Removed duplicate `-nographic -serial stdio` flags in `spawn_vm` that conflicted with NixOS's `-nographic` VM runner, added `strip_ansi_escapes` so ANSI-colored systemd target & failure lines match reliably on serial consoles, and raised the configurable VM build timeout (`ISOLINEAR_VM_BUILD_TIMEOUT_SECS`, default `900s`).

## [1.0.0] - 2026-12-07

### Added

- **Phase 5: Isolinear Chips — Shareable, Content-Addressed Capability Bundles (`pkgs/isolinear-core`, `pkgs/sensor-array`, `pkgs/agent-bridge`, `chips/`)**:
  - **Chip Specification & Pure-Rust SHA-256 Integrity Engine (`pkgs/isolinear-core/src/chips.rs`)**: Formalized `ChipManifest` (`chip.toml` parser/serializer), reproducible `flake.nix` generator (`render_chip_flake_nix`), zero-dependency FIPS 180-4 SHA-256 content verification (`sha256:<64-hex>`), kind-aware payload safety validator (`qml_panel`, `screensaver`, `theme`, `adaptive_module`, `bundle`), and `ChipManager` (`create_chip`, `inspect_chip`, `search_chips`, `list_installed`, `install_chip`, `export_asset_as_chip`).
  - **3 Verified Starter Isolinear Chips (`chips/`)**: Shipped `warp-core-monitor` (live animated QML schematic), `deep-space-screensaver` (drifting starfield & orbital chronometer QML screensaver), and `media-studio-module` (declarative NixOS adaptive module), pre-installed into `/etc/isolinear/chips` on all ISOLinear hosts.
  - **Standalone `isolinear-chip` CLI (`pkgs/agent-bridge/src/bin/isolinear-chip.rs`)**: Added `search`, `list`, `inspect`, `create`, `install`, and `export` subcommands with `--json` output and custom registry support.
  - **4 New Chip MCP Tools (`pkgs/sensor-array`, 46 MCP Tools Total)**: Registered `chip_search`, `chip_create`, `chip_install` (with immediate live Canvas hot-loading for QML panels, screensavers, and themes), and `chip_export`, plus conversational routing and Time-Travel Undo Ledger integration in `agent-bridge`.
- **Bare-Metal Hardware Profiles & Guided Installer (`modules/hardware/`, `scripts/install-isolinear.sh`, `hosts/iso/`)**:
  - Added `modules/hardware/default.nix` exposing declarative `isolinear.hardware.{gpu,printing,suspend}` options (`auto`, `intel`, `amd`, `nvidia` Wayland/DRM profiles, CUPS + Avahi network printing, and sleep/suspend toggles) and guarded 32-bit graphics enablement to `x86_64-linux`.
  - Added `scripts/install-isolinear.sh` (packaged as `isolinear-install` in `hosts/iso/default.nix`) with `--dry-run` preview mode, explicit destructive confirmation, Disko LUKS2+Btrfs partitioning, `/persist/secrets/iso-password.hash` setup, and `nixos-install`.
- **Raspberry Pi 4 "Bridge Console" Target (`hosts/pi4/default.nix`, `flake.nix`)**:
  - Added `nixosConfigurations.pi4` (`aarch64-linux`) tailored for 4 GB RAM Raspberry Pi 4 hardware with mainline ARM64 kernel + extlinux boot, VC4/V3D `cma=256M`, 50% `zstd` zramSwap, `nix.distributedBuilds = true`, and remote/API LLM defaults (`isolinear.services.agent-bridge.llm.provider`).

## [0.10.0] - 2026-12-07

### Added

- **Phase 4: General-Purpose Ship's Computer Core (`pkgs/agent-bridge`)**:
  - **Multi-Provider Streaming LLM Runtime (`llm.rs`)**: Added native **Anthropic Messages API** (`/v1/messages` SSE streaming + `tool_use`/`tool_result` correlation) and **Google Gemini API** (`streamGenerateContent?alt=sse` + `functionCall`/`functionResponse` correlation) alongside Ollama and OpenAI, with automatic provider detection from `ISOLINEAR_LLM_PROVIDER` or API keys (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OPENAI_API_KEY`).
  - **Expanded Multi-Turn Loop & Ambient Context (`planner.rs`, `main.rs`)**: Raised multi-turn agent loop default from 5 to 20 turns (configurable up to 40 via `ISOLINEAR_MAX_TURNS`), added `build_ambient_context_summary` injecting recent `~/Downloads` files and recent `timeline.db` errors into the LLM context, and added `isolinear-agent context`.
- **Self-Modifying Declarative OS (`modules/adaptive/`, `hosts/workstation/default.nix`, `pkgs/holodeck`, `pkgs/sensor-array`)**:
  - **Auto-Imported Adaptive Modules (`modules/adaptive/default.nix`)**: Automatically discovers and imports every `modules/adaptive/*.nix` module into `hosts/workstation/default.nix`, allowing the Computer to add or remove OS capabilities declaratively without fragile AST edits.
  - **4 New Agent & OS Pre-Flight MCP Tools (`pkgs/sensor-array/src/fs_nix.rs`, 42 MCP Tools Total)**: Registered `fs_list`, `fs_read`, `nix_search`, and `os_validate_adaptive_module` (real pre-flight verification in a detached Git worktree: `nix-instantiate --parse` → `git add` → `nix flake check --no-build` → optional `dry-build` & MicroVM boot check).
  - **Guest Systemd Failure Assertions (`pkgs/holodeck/src/simulation.rs`)**: Extended `VmTestResult` with `failed_units_detected` parsed from serial console output so MicroVM simulations fail cleanly if any guest unit crashes during boot.
- **Multi-Turn HUD & Rich Universal Memory (`home/modules/desktop/hud/shell.qml`, `kitty.nix`, `home/modules/default.nix`)**:
  - Upgraded the Ambient HUD with a scrollable multi-turn conversation thread (`conversationTurns`), `[ CLEAR ]` thread reset, and a live crimson **`[ ■ ABORT ]`** cancel button for active runs.
  - Enabled Kitty local Unix-socket remote control (`allow_remote_control = "socket-only"`) and upgraded the bash failure hook + `isolinear-agent record-shell-failure --stderr-excerpt` to capture bounded terminal error output directly into `timeline.db`.

## [0.9.0] - 2026-12-07

### Added

- **Phase 3: Smart Intent Opener & On-Demand Capability Engine (`pkgs/isolinear-core`, `pkgs/agent-bridge`, `home/modules/desktop/opener.nix`)**:
  - **Magic-Byte & Extension MIME Resolver (`isolinear-core::opener`)**: Added pure-Rust `detect_file_type`, `normalize_file_uri` (with `%XX` XDG URI decoding), `is_untrusted_download_path`, and `resolve_open_plan` mapping documents (`.docx`, `.odt`, `.xlsx`, `.pdf`, `.epub`), 3D models (`.stl`, `.obj`), packet captures (`.pcap`/`.pcapng`), SQLite databases, media, archives, and source code to installed native apps or binary-cached `nixpkgs#<pkg>` packages while blocking protected credential paths.
  - **Standalone `isolinear-open` Binary & `isolinear-agent open` CLI (`pkgs/agent-bridge`)**: Added `execute_intent_open` supporting `--dry-run`, automatic Bubblewrap Holodeck preview isolation for untrusted `~/Downloads` and `/tmp` payloads, direct native/`nix run` launch for trusted files, and `--promote` to stage a reversible NixOS declarative promotion proposal in `ProposalStore`.
  - **XDG MIME Handler Registration (`home/modules/desktop/opener.nix`)**: Registered `isolinear-open.desktop` and `xdg.mimeApps.defaultApplications` in Home Manager so double-clicking unfamiliar or downloaded files routes directly through the Ship's Computer.
- **Holodeck Workbench Upgrades (`pkgs/holodeck`)**:
  - **Resource Containment & Bounded Output Streaming (`sandbox.rs`)**: Added `ResourceLimits` (`max_output_bytes`, `max_memory_mb`, `max_cpu_secs`, `max_pids`), replaced unbounded `wait_with_output()` with concurrent bounded async stream readers (`stdout_truncated`/`stderr_truncated`), and enforced guest `ulimit` caps in pure safe Rust.
  - **Flake-Pinned Nix Synthesis (`synth.rs`)**: Added `synthesize_flake_nix`, `validate_nixpkgs_flake_ref`, and real `nix print-dev-env --json` resolution (`flake_ref`, `resolution_method`, `flake_nix`) with hermetic offline store cache fallback.
  - **Stateful Multi-Step Worktree Sessions (`session.rs`)**: Added `WorktreeSessionManager` enabling persistent detached Git worktrees across multiple sandboxed turns (`create_session`, `exec_in_session`, `diff_session`, `list_sessions`, `destroy_session`).
- **5 New Phase 3 MCP Tools (`pkgs/sensor-array`, 38 MCP Tools Total)**:
  - Registered `holodeck_session_create`, `holodeck_session_exec`, `holodeck_session_diff`, `holodeck_session_destroy`, and `intent_open_file`, and extended `holodeck_exec`/`holodeck_synthesize` schemas with resource limit and `flake_ref` parameters.

## [0.8.0] - 2026-12-07

### Added

- **Phase 2: Dynamic QML Canvas & Live Hot-Reload Aesthetics (`pkgs/sensor-array`, 33 MCP Tools)**:
  - **Dynamic Canvas & Theme Engine (`canvas/mod.rs`, `canvas/templates.rs`)**: Added `CanvasManager`, `ThemeConfig` (5 curated presets: `abyssal_cyan`, `warp_amber`, `nebula_violet`, `emerald_matrix`, `minimal_mono`), GPU-accelerated Qt6/QML screensaver templates (`starfield`, `orbital_clock`, `telemetry_matrix`, `minimal`), live schematic templates (`system_schematic`, `network_schematic`), and an automatic LIFO snapshot undo stack (`~/.local/state/isolinear/canvas/history/`).
  - **6 New Canvas & Theme MCP Tools**: Registered `canvas_render_qml`, `canvas_list_panels`, `canvas_dismiss`, `canvas_undo`, `theme_get`, and `theme_set` (with automatic Universal Memory auditing on mutating tools).
  - **Pure `QtQuick` Safety Validator (`validate_qml_source`)**: Enforces bounded 128 KiB QML payloads, `import QtQuick`, balanced braces, safe panel slug IDs, and blocks host process execution / secret exfiltration constructs (`Quickshell.Io`, `Process`, `Qt.openUrlExternally`, `XMLHttpRequest`, `.ssh/`, `.gnupg/`, `/etc`, `/persist`).
  - **Live Hyprland Compositor Sync (`hyprland/mod.rs`)**: Added `HyprlandClient::apply_live_aesthetics` to push live border colors, rounding, gaps, and blur changes to Hyprland without restarts.
- **Quickshell Dynamic Applet Host & Live Theme Engine (`home/modules/desktop/hud/shell.qml`)**:
  - Bound HUD chrome, top telemetry bar, and 4 GPU-accelerated desktop wallpaper backdrop modes (`grid`, `starfield`, `orbital`, `minimal`) to live `theme.json` tokens reloaded via `isolinear-agent theme` and Quickshell IPC (`reloadTheme`).
  - Added floating **Dynamic QML Canvas `PanelWindow`** (`WlrLayer.Top`) with live `Loader`, error boundary, `[ ↺ UNDO ]`, `[ ✕ ]` dismiss, and top-bar `◈ CANVAS` toggle pill (`reloadCanvas`, `dismissCanvas`).
  - Added fullscreen **Live Screensaver Preview `PanelWindow`** (`WlrLayer.Overlay`) with instant Escape/click exit (`previewScreensaver`).
- **Agent Bridge Tier-1 Visual Routing & Unified Time-Travel Undo (`pkgs/agent-bridge`)**:
  - Added Tier-1 conversational routing for live schematics/dashboards, screensaver swapping & cycling (*"The screensaver is ugly, let's change it"*), theme/wallpaper customization, and canvas listing/dismissal.
  - Wired `canvas_or_theme_change` into the unified Time-Travel Execution Ledger (`ProposalStore` + `undo_last_proposal`) so *"Computer, undo that"* and `isolinear-agent undo` revert live themes, screensavers, and dynamic QML panels in LIFO order.
  - Added `isolinear-agent theme` and `isolinear-agent canvas-dismiss` CLI subcommands.

## [0.7.0] - 2026-12-07

### Added

- **Phase 1: Complete OS Control Surface (`pkgs/sensor-array`, 27 MCP Tools)**:
  - **Display Brightness (`display/mod.rs`)**: Added `display_get_brightness` (pure safe Rust `/sys/class/backlight` reader with `brightnessctl -m` fallback) and `display_set_brightness` (absolute percentage or relative delta via native `org.freedesktop.login1` D-Bus `SetBrightness` with `brightnessctl` fallback).
  - **Bluetooth (`dbus/bluetooth.rs`)**: Added native `BlueZ` (`org.bluez`) D-Bus `bluetooth_get_status` and `bluetooth_control` (`power_on`, `power_off`, `scan`, `connect`, `disconnect`).
  - **System Health & Session Control (`system/mod.rs`)**: Added pure-Rust `system_get_health` (`/proc/uptime`, `/proc/loadavg`, `/proc/meminfo`, `/sys/class/hwmon` & `thermal_zone` temperatures) and `system_session_control` (`lock`, plus confirmation-gated `suspend`, `reboot`, `poweroff` via `org.freedesktop.login1`).
  - **Desktop Notifications & Clipboard (`desktop/mod.rs`)**: Added native D-Bus `notify_send` (`org.freedesktop.Notifications`) and bounded 64 KiB Wayland `clipboard_get` / `clipboard_set`.
  - **Event-Driven Yellow Alert Watcher (`watcher.rs`)**: Upgraded `spawn_systemd_failure_watcher` to subscribe directly to `org.freedesktop.systemd1.Manager` `JobRemoved` D-Bus signals on system and user buses (with a 30s safety-net sweep) for immediate crash detection.
- **Agent Bridge & Ambient HUD Dial Integration (`pkgs/agent-bridge`, `home/modules/desktop/hud/shell.qml`)**:
  - Extended `HudTelemetry` and the Quickshell top telemetry bar with live display brightness and connected Bluetooth device indicators (over the existing pooled MCP connection).
  - Added Tier-0 fast-path conversational routing for display brightness, Bluetooth control, system health/thermals, and session locking.
- **Living Desktop NixOS & Home Manager Essentials (`modules/`, `home/`)**:
  - Enabled `hardware.bluetooth` (`powerOnBoot = true`) in `modules/core/default.nix`.
  - Added `services.hyprpolkitagent` (graphical Wayland Polkit auth for `pkexec`), `programs.hyprlock` (ISOLinear Abyssal Void/Cyan lockscreen bound to `SUPER + SHIFT + L`), and `services.hypridle` in `home/modules/desktop/hyprlock.nix`.
  - Installed living desktop essentials (`firefox`, `neovim`, `pavucontrol`, `networkmanagerapplet`, `bluez`, `xdg-utils`, `hyprpolkitagent`, `hyprlock`, `hypridle`) and persisted `.mozilla`, `.config/isolinear`, and `.config/nvim` across ephemeral reboots in `modules/core/impermanence.nix`.

### Changed

- **Redrawn Trust Boundary for Everyday OS Freedom (`pkgs/isolinear-core`, `pkgs/sensor-array`)**:
  - Expanded `isolinear-core::path` allowed user roots to include everyday operator directories (`Downloads`, `Documents`, `Desktop`, `Pictures`, `Videos`, `Music`, `Public`, `Templates`) alongside developer directories while tightening protection on credential stores (`.ssh`, `.gnupg`, `.aws`, `.kube`, `.docker`, `.mozilla`, `.password-store`, `keyrings`, `secrets`).
  - Replaced the rigid 11-app `hyprland_dispatch exec` allowlist with safe desktop application and immutable `/nix/store/.../bin/...` launching (including validated user file paths and URLs) while continuing to block shell metacharacters, shell interpreters, privilege escalators, and unvalidated host paths.

## [0.6.0] - 2026-12-07

### Changed

- **Codified True "Star Trek Ship's Computer" Vision & 5-Phase Roadmap (`VISION.md`, `PRD.md`, `README.md`, `AGENTS.md`)**:
  - Re-anchored project mission around an intent-driven, self-synthesizing OS where the Computer runs freely across the machine as the primary interface—made safe by **Freedom Through Reversibility** (declarative NixOS + Git + Btrfs + atomic rollbacks + strict credential protection) rather than narrow container cages.
  - Defined the **5-Tier Latency & Capability Model** (Direct OS Dials `<200ms`, Live Hot-Reload QML Canvas `<2s`, Just-In-Time Smart Intent Opener & `nix run`, Self-Modifying `modules/adaptive/` OS Flake, and cross-user shareable **Isolinear Chips**).
  - Established the explicit 5-phase engineering roadmap and hardware strategy (`x86_64` VM primary iteration → bare-metal workstation & `aarch64` Raspberry Pi 4 Bridge Console).

### Removed

- **Legacy Canned Dev-Demo Cruft (`pkgs/agent-bridge`, `home/modules/desktop/hud/shell.qml`, `ONTOLOGY_REVIEW.md`)**:
  - Removed hardcoded demo handlers from `pkgs/agent-bridge/src/planner.rs` (`handle_system_modification_scenario` Ollama/ROCm snippet template, `handle_disposable_workspace_scenario` hardcoded `src/main.cpp` `sed` leak fixture, and `handle_workspace_layout_synthesis` hardcoded workspace-2 `nvim`/`localhost:3000` launcher) along with ~260 lines of stale demo-only test assertions.
  - Removed hardcoded `"src/main.cpp"` and `"ollama"` fallback literals from `pkgs/agent-bridge/src/proposal.rs`.
  - Replaced canned demo suggestion chips in `home/modules/desktop/hud/shell.qml` with truthful, working Ship's Computer prompts.
  - Deleted stale point-in-time `ONTOLOGY_REVIEW.md` audit snapshot.

## [0.5.8] - 2026-12-04

### Fixed

- **Layer 3 / Layer 5 Telemetry Separation & Bounded Retention (`pkgs/sensor-array`, `pkgs/agent-bridge`)**:
  - Excluded high-frequency read-only telemetry tools (`network_get_status`, `power_get_status`, `audio_get_status`, `hyprland_get_*`, `systemd_list_units`, etc.) and explicit `timeline_record_event` calls from automatic `tool_execution` logging (`is_audit_worthy_tool`) so 5-second HUD polling no longer floods `timeline.db` or evicts Yellow Alert events.
  - Implemented bounded row pruning (`MAX_TIMELINE_ROWS = 10_000`, `TimelineStore::prune_excess_rows`), 8 KiB UTF-8 output truncation, and `event_types` array filtering on `timeline_query`.
  - Added reusable `McpSession` connection pooling (`McpClient::connect`) for `query_hud_telemetry` and filtered Yellow Alert queries explicitly to `["service_failure", "service_recovery"]`.
- **Trust-Boundary & Sandbox Hardening (`pkgs/isolinear-core`, `pkgs/holodeck`, `pkgs/sensor-array`, `modules/`, `hosts/`)**:
  - Enforced an explicit desktop-launcher allowlist on `hyprland_dispatch` `exec <cmd>` (`is_allowed_hyprland_exec`) blocking arbitrary shell/host command execution outside Holodeck.
  - Guarded `systemd_restart_unit` with `is_unit_allowed_for_restart` blocking critical session/boot/security infrastructure units.
  - Switched `holodeck::sandbox` to pass `--clearenv` and `--setenv` directly to `bwrap`, blocked all `LD_*` and glibc/shell-startup overrides (`GCONV_PATH`, `GLIBC_TUNABLES`, `HOSTALIASES`, `LOCPATH`, `MALLOC_TRACE`, `PROMPT_COMMAND`, `IFS`), and rejected bare `/tmp`/`/var/tmp` bind sources and protected sandbox mount destinations.
  - Added `/nix` to `is_forbidden_root` and restricted `is_within_allowed_project_dir` to `$HOME` and `/home/iso` (blocking other users' home trees).
  - Removed `"/tmp"` from `dev.allowedDirectories` in `hosts/workstation/default.nix`, restricted `nix.settings.trusted-users` to `["root"]` (with `allowed-users = ["root" "@wheel"]` and `sandbox = true`), stopped writing plaintext initial passwords to `/persist/secrets/`, and wired `isolinear.services.agent-bridge.enable`.
- **Elimination of Verification Theater (`pkgs/holodeck`, `pkgs/agent-bridge`)**:
  - Fixed `holodeck::synth` default verification command to fail closed (exit 1 with `[MISSING]`) when requested packages are absent from the local Nix store, and added `nix build` resolution when `--network` is explicitly enabled.
  - Fixed Scenario A to check `nix-instantiate --parse` results, resolve real allowlisted flake targets (`ISOLINEAR_FLAKE_DIR`), refuse to fabricate `PASSED (3.4s)` when `sensor-array` is offline, and report `STAGED` or `SKIPPED` honestly in `apply_system_change` instead of `SUCCESS` on no-ops.
  - Fixed Scenario B by removing in-sandbox `git status --short` (which exited 128 because host `.git` is unmounted inside `bwrap`), preventing silent fallback to a hardcoded mock diff when `sensor-array` is online.
  - Stopped `handle_holodeck_synthesize` from fabricating mock `exit_code: 0` success when `sensor-array` is online and synthesis fails; labeled offline `shell.nix` generation honestly as `offline_draft`.
- **Layer 4 Runtime & UI Correctness (`pkgs/agent-bridge`, `home/modules/desktop/hud/shell.qml`)**:
  - Fixed OpenAI SSE streaming in `llm.rs` to accumulate fragmented `tool_calls` deltas by `index` and format OpenAI assistant `tool_calls` and `role: "tool"` `tool_call_id` fields properly.
  - Added direct `isolinear-agent dispatch --command <CMD>` subcommand and heuristic `"switch to workspace N"` routing; wired Quickshell top-bar workspace pills directly to `dispatch`.
  - Fixed `shell.qml` card badges to wait for `applyProc` exit status instead of optimistically marking `APPLIED`/`REVERTED` on click, and wired `[ ↺ UNDO ]` to target the clicked card's `proposal_id`.
  - Updated `voice.rs` timeout handling to send `SIGINT` before `SIGKILL` so `pw-record` finalizes WAV headers cleanly.
- **Release & Documentation Truthfulness (`scripts/check_version_bump.sh`, `ONTOLOGY_REVIEW.md`, `README.md`, `VISION.md`, `PRD.md`)**:
  - Extended `scripts/check_version_bump.sh` to enforce version parity across all `pkgs/*/default.nix` derivations.
  - Replaced inaccurate claims in `ONTOLOGY_REVIEW.md`, `README.md`, `VISION.md`, and `PRD.md` with verified ground-truth behavior.

## [0.5.7] - 2026-11-07

### Dependencies

- Bump `rusqlite` from 0.40.2 to 0.41.1.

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
