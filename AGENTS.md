# Agent Guidelines & Verification Standards for ISOLinear

Welcome to the **ISOLinear** repository. This document defines the engineering standards, architectural invariants, and mandatory testing methodologies required for all autonomous coding agents and human contributors working on this codebase.

---

## 1. Mandatory Skill: Real-Testing

All agents operating in this repository must use and adhere to the [**real-testing**](https://github.com/Corvidae-Coding-Projects/real-testing) skill located at [`.agents/skills/real-testing`](file:///.agents/skills/real-testing/SKILL.md).

> **Core Philosophy**:
> *Build it. Run it. Operate the changed feature. Explore how it fails. Preserve what you discover.*

### Verification Invariants
1. **Never equate compilation with verification**: Successful compilation (`cargo check`), green unit tests, or zero lints are *intermediate evidence* only. You have not finished a task until you exercise the changed behavior through its real user or caller interface.
2. **Operate through real interfaces**:
   - **CLI Tools (`holodeck`, `isolinear-agent`)**: Invoke the built binary in `target/debug/` or via Nix with realistic arguments, flags, and inputs; verify stdout, stderr, exit codes, and generated artifacts on disk.
   - **MCP Daemon & Services (`sensor-array`)**: Connect to the real IPC/D-Bus interfaces or call registered MCP tools directly in-process; verify JSON payloads, state transitions, and error formatting.
   - **NixOS Systems & MicroVMs**: Build and execute the simulation harness (`holodeck test-vm` or `nix build .#packages.<system>.vm`); observe serial console startup and target transitions.
3. **Explore systematically**:
   - Probe boundary conditions, invalid inputs, and adversarial attempts (e.g. symlink loop escapes, path traversal, flag injections, shell metacharacters).
   - Verify mutual exclusion rules (e.g. `--workspace` vs `--worktree`) produce clear errors rather than panics or corrupted states.
4. **Preserve discovered defects**:
   - Any confirmed bug or regression discovered during development must be preserved as an automated replayable test in `tests/` before marking the task complete.

---

## 2. Architectural Guardrails & Invariants

ISOLinear enforces strict operating system guarantees to protect host integrity:

### A. Host Inviolability & Sandboxing (Layer 2)
- Generative builds, AI worker scripts, and untrusted execution **must** run inside ephemeral Bubblewrap (`bwrap`) containers.
- When working on Git repositories, utilize the **Ephemeral Git Worktree** engine (`holodeck::worktree::EphemeralWorktree` or `--worktree <REPO>`). Generative modifications occur in an isolated detached worktree (`git worktree add --detach`), and patch diffs are captured before automated teardown (`git worktree remove --force` / `git worktree prune`).
- The host working tree and personal home directories (`~/.ssh`, `~/.gnupg`, etc.) must remain pristine and unexposed.

### B. Rust Best Practices Blueprint
Every Rust crate in `pkgs/` must strictly enforce:
- `#![forbid(unsafe_code)]` — Safe Rust only.
- Strict linter denial: `#![deny(clippy::all, clippy::pedantic, clippy::nursery, clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
- Zero unhandled panics or unwraps in library and daemon runtime paths.
- Typed domain errors preserving source errors via `thiserror #[from]`.
- Asynchronous safety: drop Mutex/RwLock guards before `.await` points to avoid deadlocks.

### C. Direct In-Process Integration (No Subprocess Leaks)
- `sensor-array` incorporates `holodeck` directly as a Cargo workspace dependency. Do **not** spawn `holodeck` CLI subprocesses from within the daemon.
- Do not shell out to CLI tools (`wpctl`, `journalctl`, `systemctl`) when native D-Bus or PipeWire interfaces are available. Use direct D-Bus properties and methods, providing defensive diagnostic fallbacks if an external utility is missing.

### D. Hermetic Nix Flake Derivations
- The entire repository is governed by `flake.nix`.
- Each package derivation in `pkgs/*/default.nix` must set:
  ```nix
  src = lib.cleanSource ../..;
  buildAndTestSubdir = "pkgs/<crate-name>";
  cargoLock = { lockFile = ../../Cargo.lock; };
  ```
- Any build-time or test-time tools (e.g. `git`, `pkg-config`, `bubblewrap`) must be explicitly declared in `nativeBuildInputs` or `nativeCheckInputs`.
- Always verify changes with `nix flake check` and `nix build`.

---

## 3. Standard Verification Checklist

Before submitting code changes or closing tasks, run the following verification sequence:

```bash
# 1. Format check
nix develop --command cargo fmt --check

# 2. Strict linter check
nix develop --command cargo clippy --all-targets -- -D warnings

# 3. Full test suite execution
nix develop --command cargo test --all-targets

# 4. Flake evaluation and packaging check
nix flake check

# 5. Hermetic package builds
nix build .#packages.x86_64-linux.isolinear-core \
          .#packages.x86_64-linux.holodeck \
          .#packages.x86_64-linux.sensor-array \
          .#packages.x86_64-linux.agent-bridge --no-link

# 6. Real-Testing operational validation
target/debug/<binary> <real-operation-scenario>
```
