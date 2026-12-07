//! End-to-end integration tests for the Star Trek Computer architectural capabilities:
//! 1. Stateful multi-turn session memory & conversational follow-up resolution.
//! 2. Transactional proposal staging and real Git patch application (`isolinear-agent apply`).
//! 3. Omniscient shell failure hook (`isolinear-agent record-shell-failure`).
//! 4. Toggle push-to-talk voice PID coordination (`isolinear-agent voice --stop`).

use agent_bridge::proposal::{PendingProposal, ProposalStore};
use agent_bridge::session::{resolve_followup_intent, FollowUpIntent, SessionStore};

#[test]
fn test_multi_turn_session_followup_continuity() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let session_file = tmp.path().join("session.json");
    let store = SessionStore::with_path(&session_file);

    // Turn 1: User inspects a service
    store.record_turn(
        "Check status of postgresql.service",
        "Service postgresql.service is failed",
        Some("postgresql.service"),
        Some(("prop-pg-fix", "apply_system_change")),
    )?;
    let state = store.load();
    assert_eq!(state.last_unit.as_deref(), Some("postgresql.service"));
    assert_eq!(state.last_proposal_id.as_deref(), Some("prop-pg-fix"));

    // Turn 2: Conversational follow-up ("Show me its logs") resolves to the active unit
    let intent = resolve_followup_intent("Show me its logs", &state);
    assert_eq!(
        intent,
        Some(FollowUpIntent::UnitLogs("postgresql.service".to_string()))
    );

    // Turn 3: Conversational follow-up ("Restart that service")
    let intent = resolve_followup_intent("Restart that service", &state);
    assert_eq!(
        intent,
        Some(FollowUpIntent::RestartUnit(
            "postgresql.service".to_string()
        ))
    );

    // Turn 4: Star Trek Computer approval ("Computer, engage")
    let intent = resolve_followup_intent("Computer, engage", &state);
    assert_eq!(
        intent,
        Some(FollowUpIntent::ApplyProposal {
            action: "apply_system_change".to_string(),
            target: None
        })
    );

    store.clear()?;
    let cleared = store.load();
    assert!(cleared.messages.is_empty());
    assert!(cleared.last_unit.is_none());
    Ok(())
}

#[tokio::test]
async fn test_cli_transactional_git_patch_apply_and_session_subcommands(
) -> Result<(), Box<dyn std::error::Error>> {
    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let dead_socket = tmp.path().join("dead_sensor.sock");

    // 1. Initialize a real temporary Git repository
    let repo_dir = tmp.path().join("project_repo");
    std::fs::create_dir_all(&repo_dir)?;
    let init_status = tokio::process::Command::new("git")
        .args(["-C", &repo_dir.to_string_lossy(), "init"])
        .status()
        .await?;
    assert!(init_status.success());

    let src_dir = repo_dir.join("src");
    std::fs::create_dir_all(&src_dir)?;
    let main_cpp = src_dir.join("main.cpp");
    std::fs::write(
        &main_cpp,
        "#include <iostream>\nint main() {\n    int* buf = new int[1024];\n    return 0;\n}\n",
    )?;

    // 2. Stage a verified PendingProposal in ProposalStore
    let diff = "--- a/src/main.cpp\n+++ b/src/main.cpp\n@@ -1,5 +1,5 @@\n #include <iostream>\n int main() {\n-    int* buf = new int[1024];\n+    std::vector<int> buf(1024);\n     return 0;\n }\n";
    let store = ProposalStore::with_dir(&proposal_dir);
    let prop = PendingProposal {
        id: "prop-worktree-patch".to_string(),
        category: "diff_inspector".to_string(),
        title: "Worktree Patch — src/main.cpp".to_string(),
        summary: "Verified in Bubblewrap".to_string(),
        diff: diff.to_string(),
        status: "verified".to_string(),
        action: "apply_git_patch".to_string(),
        action_label: "Apply Patch".to_string(),
        target: repo_dir.to_string_lossy().to_string(),
        created_at: 1_700_000_000,
    };
    store.save(&prop)?;

    // 3. Invoke `isolinear-agent apply --action apply_git_patch --target <repo_dir>`
    let out = tokio::process::Command::new(bin_path)
        .args([
            "apply",
            "--action",
            "apply_git_patch",
            "--target",
            &repo_dir.to_string_lossy(),
        ])
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(
        out.status.success(),
        "isolinear-agent apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 4. Verify the host repository file was transactionally patched on disk
    let patched_content = std::fs::read_to_string(&main_cpp)?;
    assert!(
        patched_content.contains("std::vector<int> buf(1024);"),
        "Expected real git patch to be applied to src/main.cpp, got:\n{patched_content}"
    );

    // 5. Exercise `isolinear-agent session` and `isolinear-agent session --clear`
    let session_out = tokio::process::Command::new(bin_path)
        .arg("session")
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .output()
        .await?;
    assert!(session_out.status.success());

    let clear_out = tokio::process::Command::new(bin_path)
        .args(["session", "--clear"])
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .output()
        .await?;
    assert!(clear_out.status.success());

    // 6. Exercise `isolinear-agent record-shell-failure --quiet` (non-blocking even if daemon is down)
    let shell_out = tokio::process::Command::new(bin_path)
        .args([
            "record-shell-failure",
            "--command",
            "cargo build --release",
            "--exit-code",
            "101",
            "--cwd",
            &repo_dir.to_string_lossy(),
            "--quiet",
        ])
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(
        shell_out.status.success(),
        "record-shell-failure --quiet must never block or fail user interactive shells"
    );

    // Also verify SIGINT (exit code 130) is ignored cleanly even without --quiet
    let sigint_out = tokio::process::Command::new(bin_path)
        .args([
            "record-shell-failure",
            "--command",
            "sleep 100",
            "--exit-code",
            "130",
        ])
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(
        sigint_out.status.success(),
        "record-shell-failure must ignore exit code 130 (Ctrl+C SIGINT)"
    );

    // 7. Exercise `isolinear-agent voice --stop` when no recording is active
    let voice_stop_out = tokio::process::Command::new(bin_path)
        .args(["voice", "--stop"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .output()
        .await?;
    assert!(voice_stop_out.status.success());

    // 8. Exercise `isolinear-agent triage` and `apply --action restart_systemd_unit`
    let triage_out = tokio::process::Command::new(bin_path)
        .arg("triage")
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(triage_out.status.success());
    let triage_stdout = String::from_utf8_lossy(&triage_out.stdout);
    assert!(
        triage_stdout.contains("ALL SYSTEMS NOMINAL"),
        "Expected nominal status report when no failures are active, got:\n{triage_stdout}"
    );

    let restart_apply_out = tokio::process::Command::new(bin_path)
        .args([
            "apply",
            "--action",
            "restart_systemd_unit",
            "--target",
            "postgresql.service",
        ])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(restart_apply_out.status.success());
    let restart_stdout = String::from_utf8_lossy(&restart_apply_out.stdout);
    assert!(
        restart_stdout.contains("Yellow Alert Cleared"),
        "Expected Yellow Alert Cleared confirmation, got:\n{restart_stdout}"
    );

    Ok(())
}

#[tokio::test]
async fn test_cli_time_travel_undo_engine_and_lifo_ledger() -> Result<(), Box<dyn std::error::Error>>
{
    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let repo_dir = tmp.path().join("time_travel_repo");
    let dead_socket = tmp.path().join("nonexistent-sensor-array.sock");
    std::fs::create_dir_all(&repo_dir)?;

    let init_status = tokio::process::Command::new("git")
        .args(["-C", &repo_dir.to_string_lossy(), "init"])
        .status()
        .await?;
    assert!(init_status.success());

    let target_file = repo_dir.join("engine.rs");
    std::fs::write(&target_file, "fn warp_factor() -> u32 {\n    1\n}\n")?;

    let store = ProposalStore::with_dir(&proposal_dir);

    // 1. Stage and apply Patch #1 (warp_factor 1 -> 5)
    let prop1 = PendingProposal {
        id: "prop-warp-5".to_string(),
        category: "diff_inspector".to_string(),
        title: "Increase warp factor to 5".to_string(),
        summary: "Verified".to_string(),
        diff: "--- a/engine.rs\n+++ b/engine.rs\n@@ -1,3 +1,3 @@\n fn warp_factor() -> u32 {\n-    1\n+    5\n }\n".to_string(),
        status: "verified".to_string(),
        action: "apply_git_patch".to_string(),
        action_label: "Apply Patch".to_string(),
        target: repo_dir.to_string_lossy().to_string(),
        created_at: 1_700_000_001,
    };
    store.save(&prop1)?;

    let apply1 = tokio::process::Command::new(bin_path)
        .args(["apply", "--action", "apply_git_patch"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(apply1.status.success());
    assert_eq!(
        std::fs::read_to_string(&target_file)?,
        "fn warp_factor() -> u32 {\n    5\n}\n"
    );

    // 2. Stage and apply Patch #2 (warp_factor 5 -> 9)
    let prop2 = PendingProposal {
        id: "prop-warp-9".to_string(),
        category: "diff_inspector".to_string(),
        title: "Increase warp factor to 9".to_string(),
        summary: "Verified".to_string(),
        diff: "--- a/engine.rs\n+++ b/engine.rs\n@@ -1,3 +1,3 @@\n fn warp_factor() -> u32 {\n-    5\n+    9\n }\n".to_string(),
        status: "verified".to_string(),
        action: "apply_git_patch".to_string(),
        action_label: "Apply Patch".to_string(),
        target: repo_dir.to_string_lossy().to_string(),
        created_at: 1_700_000_002,
    };
    store.save(&prop2)?;

    let apply2 = tokio::process::Command::new(bin_path)
        .args(["apply", "--action", "apply_git_patch"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(apply2.status.success());
    assert_eq!(
        std::fs::read_to_string(&target_file)?,
        "fn warp_factor() -> u32 {\n    9\n}\n"
    );

    // 3. List execution ledger via `isolinear-agent undo --list`
    let list_out = tokio::process::Command::new(bin_path)
        .args(["undo", "--list"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .output()
        .await?;
    assert!(list_out.status.success());
    let list_stdout = String::from_utf8_lossy(&list_out.stdout);
    assert!(list_stdout.contains("prop-warp-9"));
    assert!(list_stdout.contains("prop-warp-5"));

    // 4. Say "Computer, undo that" via `isolinear-agent run` -> reverts Patch #2 (9 -> 5)
    let undo_voice_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, undo that"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(undo_voice_out.status.success());
    let undo_voice_stdout = String::from_utf8_lossy(&undo_voice_out.stdout);
    assert!(
        undo_voice_stdout.contains("Time-Travel Rollback: `REVERTED`"),
        "Expected Time-Travel Rollback confirmation, got:\n{undo_voice_stdout}"
    );
    assert!(undo_voice_stdout.contains("prop-warp-9"));
    assert_eq!(
        std::fs::read_to_string(&target_file)?,
        "fn warp_factor() -> u32 {\n    5\n}\n"
    );

    // 5. Run `isolinear-agent undo` directly via CLI -> reverts Patch #1 (5 -> 1)
    let undo_cli_out = tokio::process::Command::new(bin_path)
        .arg("undo")
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(undo_cli_out.status.success());
    let undo_cli_stdout = String::from_utf8_lossy(&undo_cli_out.stdout);
    assert!(undo_cli_stdout.contains("prop-warp-5"));
    assert_eq!(
        std::fs::read_to_string(&target_file)?,
        "fn warp_factor() -> u32 {\n    1\n}\n"
    );

    // 6. Calling `isolinear-agent undo` when the ledger has no remaining active changes emits an Error event
    let empty_undo_out = tokio::process::Command::new(bin_path)
        .arg("undo")
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(empty_undo_out.status.success());
    let empty_undo_stdout = String::from_utf8_lossy(&empty_undo_out.stdout);
    assert!(
        empty_undo_stdout.contains("No active applied changes found"),
        "Expected clear message when ledger is empty, got:\n{empty_undo_stdout}"
    );

    Ok(())
}

#[tokio::test]
async fn test_live_ephemeral_environment_synthesis_engage_and_undo_e2e(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let dead_socket = tmp.path().join("nonexistent-sensor.sock");
    let ws_dir = tmp.path().join("synth-workspace");
    std::fs::create_dir_all(&ws_dir)?;

    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let shell_nix_file = ws_dir.join("shell.nix");

    // 1. Request ephemeral environment synthesis via natural language
    let synth_prompt = format!(
        "Computer, spin up a holodeck with python, jq, and rg in {}",
        ws_dir.display()
    );
    let synth_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", &synth_prompt])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(synth_out.status.success());
    let synth_stdout = String::from_utf8_lossy(&synth_out.stdout);
    assert!(
        synth_stdout.contains("\"name\":\"holodeck_synthesize\""),
        "Expected holodeck_synthesize tool call in output:\n{synth_stdout}"
    );
    assert!(
        synth_stdout.contains("\"action\":\"save_synthesized_env\""),
        "Expected save_synthesized_env card proposal in output:\n{synth_stdout}"
    );
    // Host inviolability: shell.nix must NOT exist in the workspace before approval!
    assert!(
        !shell_nix_file.exists(),
        "Host workspace must remain untouched prior to transactional approval"
    );

    // 2. Approve via "Computer, engage" -> persists shell.nix into workspace
    let engage_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, engage"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(engage_out.status.success());
    let engage_stdout = String::from_utf8_lossy(&engage_out.stdout);
    assert!(
        engage_stdout.contains("Synthesized Environment Persisted: `SAVED`"),
        "Expected SAVED confirmation, got:\n{engage_stdout}"
    );
    assert!(
        shell_nix_file.is_file(),
        "Expected shell.nix to be written after 'Computer, engage'"
    );
    let saved_nix = std::fs::read_to_string(&shell_nix_file)?;
    assert!(saved_nix.contains("pkgs.mkShell {"));
    assert!(saved_nix.contains("python3"));
    assert!(saved_nix.contains("jq"));
    assert!(saved_nix.contains("ripgrep"));

    // 3. Revert via "Computer, undo that" -> removes synthesized shell.nix
    let undo_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, undo that"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(undo_out.status.success());
    let undo_stdout = String::from_utf8_lossy(&undo_out.stdout);
    assert!(undo_stdout.contains("Time-Travel Rollback: `REVERTED`"));
    assert!(
        !shell_nix_file.exists(),
        "Expected shell.nix to be removed after 'Computer, undo that'"
    );

    Ok(())
}

#[tokio::test]
async fn test_system_apply_truthfulness_and_workspace_switch_routing(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let dead_socket = tmp.path().join("nonexistent-sensor.sock");
    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");

    // 1. apply_system_change against an invalid/non-allowlisted target must report SKIPPED, not SUCCESS
    let noop_apply = tokio::process::Command::new(bin_path)
        .args([
            "apply",
            "--action",
            "apply_system_change",
            "--target",
            "Bare Metal (/etc/nixos)",
        ])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(noop_apply.status.success());
    let noop_stdout = String::from_utf8_lossy(&noop_apply.stdout);
    assert!(
        noop_stdout.contains("SKIPPED"),
        "No-op apply_system_change must report SKIPPED honestly, got:\n{noop_stdout}"
    );
    assert!(
        !noop_stdout.contains("Generation Switch: `SUCCESS`"),
        "No-op apply_system_change must never report SUCCESS, got:\n{noop_stdout}"
    );

    // 3. "switch to workspace 3" must dispatch hyprland_dispatch (not hyprland_get_windows)
    let ws_out = tokio::process::Command::new(bin_path)
        .args([
            "run",
            "--heuristic-only",
            "--prompt",
            "switch to workspace 3",
        ])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(ws_out.status.success());
    let ws_stdout = String::from_utf8_lossy(&ws_out.stdout);
    assert!(
        ws_stdout.contains("\"name\":\"hyprland_dispatch\"")
            && ws_stdout.contains("\"command\":\"workspace 3\""),
        "switch to workspace 3 must invoke hyprland_dispatch, got:\n{ws_stdout}"
    );

    // 4. Direct `dispatch` subcommand exits 1 cleanly when sensor-array is offline
    let dispatch_out = tokio::process::Command::new(bin_path)
        .args(["dispatch", "--command", "workspace 3"])
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert_eq!(
        dispatch_out.status.code(),
        Some(1),
        "isolinear-agent dispatch must exit 1 when daemon is offline"
    );

    Ok(())
}

#[tokio::test]
async fn test_session_and_proposal_ledger_survive_simulated_reboot_via_xdg_state_home(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let fake_home = tmp.path().join("home_iso");
    let runtime_boot_1 = tmp.path().join("run_boot_1");
    let runtime_boot_2 = tmp.path().join("run_boot_2");
    let dead_socket = tmp.path().join("nonexistent-sensor.sock");
    let ws_dir = fake_home.join("workspace").join("reboot-project");
    std::fs::create_dir_all(&ws_dir)?;
    std::fs::create_dir_all(&runtime_boot_1)?;
    std::fs::create_dir_all(&runtime_boot_2)?;

    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let shell_nix_file = ws_dir.join("shell.nix");

    // Boot 1: Stage an environment synthesis proposal using default paths (no ISOLINEAR_* overrides)
    let synth_prompt = format!(
        "Computer, spin up a holodeck with jq and rg in {}",
        ws_dir.display()
    );
    let stage_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", &synth_prompt])
        .env("HOME", &fake_home)
        .env_remove("XDG_STATE_HOME")
        .env_remove("ISOLINEAR_PROPOSAL_DIR")
        .env_remove("ISOLINEAR_SESSION_FILE")
        .env("XDG_RUNTIME_DIR", &runtime_boot_1)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(stage_out.status.success());

    // Verify state files were created under $HOME/.local/state/isolinear (persisted by impermanence)
    let state_dir = fake_home.join(".local/state/isolinear");
    assert!(
        state_dir.join("session.json").is_file(),
        "Expected session.json in ~/.local/state/isolinear"
    );
    assert!(
        state_dir.join("proposals/latest.json").is_file(),
        "Expected proposals/latest.json in ~/.local/state/isolinear"
    );

    // Simulate a reboot: completely wipe Boot 1's XDG_RUNTIME_DIR tmpfs!
    std::fs::remove_dir_all(&runtime_boot_1)?;

    // Boot 2: Operator says "Computer, engage" after reboot -> agent remembers session & proposal!
    let engage_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, engage"])
        .env("HOME", &fake_home)
        .env_remove("XDG_STATE_HOME")
        .env_remove("ISOLINEAR_PROPOSAL_DIR")
        .env_remove("ISOLINEAR_SESSION_FILE")
        .env("XDG_RUNTIME_DIR", &runtime_boot_2)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(engage_out.status.success());
    let engage_stdout = String::from_utf8_lossy(&engage_out.stdout);
    assert!(
        engage_stdout.contains("Synthesized Environment Persisted: `SAVED`"),
        "Expected 'Computer, engage' to succeed after simulated reboot, got:\n{engage_stdout}"
    );
    assert!(shell_nix_file.is_file());

    // Simulate another reboot before undoing!
    std::fs::remove_dir_all(&runtime_boot_2)?;
    let runtime_boot_3 = tmp.path().join("run_boot_3");
    std::fs::create_dir_all(&runtime_boot_3)?;

    // Boot 3: Operator says "Computer, undo that" -> Execution Ledger in ~/.local/state/isolinear/proposals/ledger reverses it!
    let undo_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, undo that"])
        .env("HOME", &fake_home)
        .env_remove("XDG_STATE_HOME")
        .env_remove("ISOLINEAR_PROPOSAL_DIR")
        .env_remove("ISOLINEAR_SESSION_FILE")
        .env("XDG_RUNTIME_DIR", &runtime_boot_3)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(undo_out.status.success());
    let undo_stdout = String::from_utf8_lossy(&undo_out.stdout);
    assert!(
        undo_stdout.contains("Time-Travel Rollback: `REVERTED`"),
        "Expected 'Computer, undo that' to succeed after simulated reboot, got:\n{undo_stdout}"
    );
    assert!(!shell_nix_file.exists());

    Ok(())
}

#[tokio::test]
async fn test_phase2_dynamic_canvas_screensaver_and_unified_undo_over_mcp(
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixListener;

    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");
    let tmp = tempfile::tempdir()?;
    let sock_path = tmp.path().join("mock_sensor.sock");
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let fake_home = tmp.path().join("home");
    std::fs::create_dir_all(&fake_home)?;

    let listener = UnixListener::bind(&sock_path)?;
    let calls = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
    let calls_srv = std::sync::Arc::clone(&calls);

    let server_handle = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let calls_conn = std::sync::Arc::clone(&calls_srv);
            tokio::spawn(async move {
                let (reader, mut writer) = stream.into_split();
                let mut lines = BufReader::new(reader).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(req) = serde_json::from_str::<serde_json::Value>(&line) else {
                        continue;
                    };
                    let Some(id) = req.get("id").cloned() else {
                        // JSON-RPC notifications (e.g. notifications/initialized) expect no response
                        continue;
                    };
                    let method = req
                        .get("method")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    let result = if method == "initialize" {
                        serde_json::json!({
                            "protocolVersion": "2024-11-05",
                            "capabilities": {},
                            "serverInfo": { "name": "mock-sensor", "version": "0.8.0" }
                        })
                    } else if method == "tools/call" {
                        let tool_name = req["params"]["name"].as_str().unwrap_or("").to_string();
                        calls_conn.lock().await.push(tool_name.clone());
                        let payload = match tool_name.as_str() {
                            "theme_get" => serde_json::json!({
                                "name": "abyssal_cyan",
                                "accent": "#00e5ff",
                                "wallpaper_style": "grid",
                                "screensaver_style": "starfield",
                                "revision": 1
                            }),
                            "theme_set" => serde_json::json!({
                                "name": "abyssal_cyan",
                                "accent": "#00e5ff",
                                "wallpaper_style": "grid",
                                "screensaver_style": "orbital_clock",
                                "revision": 2
                            }),
                            "canvas_render_qml" => serde_json::json!({
                                "id": "network-schematic",
                                "title": "Network Conduit Schematic",
                                "kind": "schematic",
                                "qml_path": "/tmp/mock-canvas/panels/network-schematic.qml",
                                "revision": 42,
                                "updated_at": 1_700_000_000
                            }),
                            "canvas_list_panels" => serde_json::json!({
                                "canvas_dir": "/tmp/mock-canvas",
                                "active_panel": null,
                                "panels": [],
                                "screensaver_path": "/tmp/mock-canvas/screensaver.qml",
                                "undo_depth": 1
                            }),
                            "canvas_undo" => serde_json::json!({
                                "snapshot_id": "snap-001",
                                "kind": "theme",
                                "target_path": "/tmp/mock-canvas/theme.json"
                            }),
                            _ => serde_json::json!({ "ok": true }),
                        };
                        serde_json::json!({
                            "content": [{ "type": "text", "text": payload.to_string() }],
                            "isError": false
                        })
                    } else {
                        serde_json::json!({})
                    };
                    let resp = serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result });
                    let _ = writer.write_all(format!("{resp}\n").as_bytes()).await;
                    let _ = writer.flush().await;
                }
            });
        }
    });

    // 1. `isolinear-agent theme` returns live JSON { theme, canvas }
    let theme_out = tokio::process::Command::new(bin_path)
        .args(["theme"])
        .env("HOME", &fake_home)
        .env("SENSOR_ARRAY_SOCKET", &sock_path)
        .output()
        .await?;
    assert!(theme_out.status.success());
    let theme_json: serde_json::Value = serde_json::from_slice(&theme_out.stdout)?;
    assert_eq!(theme_json["theme"]["name"], "abyssal_cyan");
    assert_eq!(
        theme_json["canvas"]["screensaver_path"],
        "/tmp/mock-canvas/screensaver.qml"
    );

    // 2. "Pull up a live network schematic" -> routes to canvas_render_qml (NOT network_get_status)
    let schematic_out = tokio::process::Command::new(bin_path)
        .args([
            "run",
            "--heuristic-only",
            "--prompt",
            "Pull up a live network schematic",
        ])
        .env("HOME", &fake_home)
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &sock_path)
        .output()
        .await?;
    assert!(schematic_out.status.success());
    let schematic_stdout = String::from_utf8_lossy(&schematic_out.stdout);
    assert!(
        schematic_stdout.contains("Dynamic QML Canvas: `HOT-LOADED`"),
        "Expected schematic hot-load output, got:\n{schematic_stdout}"
    );

    // 3. "The screensaver is ugly, change it to orbital clock" -> routes to theme_set
    let saver_out = tokio::process::Command::new(bin_path)
        .args([
            "run",
            "--heuristic-only",
            "--prompt",
            "The screensaver is ugly, change it to orbital clock",
        ])
        .env("HOME", &fake_home)
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &sock_path)
        .output()
        .await?;
    assert!(saver_out.status.success());
    let saver_stdout = String::from_utf8_lossy(&saver_out.stdout);
    assert!(
        saver_stdout.contains("Live Screensaver Updated: `orbital_clock`"),
        "Expected orbital_clock screensaver update, got:\n{saver_stdout}"
    );

    // 4. "Computer, undo that" -> invokes canvas_undo via unified Execution Ledger
    let undo_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, undo that"])
        .env("HOME", &fake_home)
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &sock_path)
        .output()
        .await?;
    assert!(undo_out.status.success());
    let undo_stdout = String::from_utf8_lossy(&undo_out.stdout);
    assert!(
        undo_stdout.contains("Time-Travel Rollback: `REVERTED`"),
        "Expected canvas rollback, got:\n{undo_stdout}"
    );
    assert!(
        undo_stdout.contains("`true`"),
        "Expected On-Disk State Reversed: true, got:\n{undo_stdout}"
    );

    let recorded_calls = calls.lock().await.clone();
    assert!(recorded_calls.iter().any(|c| c == "canvas_render_qml"));
    assert!(recorded_calls.iter().any(|c| c == "theme_set"));
    assert!(recorded_calls.iter().any(|c| c == "canvas_undo"));

    server_handle.abort();
    Ok(())
}

#[tokio::test]
async fn test_phase3_isolinear_open_binary_and_promotion_staging(
) -> Result<(), Box<dyn std::error::Error>> {
    let opener_bin = env!("CARGO_BIN_EXE_isolinear-open");
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let downloads = tmp.path().join("Downloads");
    std::fs::create_dir_all(&downloads)?;

    // Create a mock OOXML .docx (ZIP magic bytes) with a space in the filename
    let docx = downloads.join("Mission Briefing.docx");
    std::fs::write(&docx, b"PK\x03\x04mock-docx-stream")?;
    let uri = format!("file://{}", docx.to_string_lossy().replace(' ', "%20"));

    let out = tokio::process::Command::new(opener_bin)
        .args([&uri, "--dry-run", "--promote", "--json"])
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .output()
        .await?;
    assert!(
        out.status.success(),
        "isolinear-open failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(parsed["executed"], false);
    assert_eq!(
        parsed["plan"]["file_type"]["mime_type"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    assert_eq!(parsed["plan"]["nixpkgs_package"], "libreoffice");
    assert_eq!(parsed["plan"]["untrusted_download"], true);
    assert_eq!(
        parsed["promoted_proposal_id"],
        "prop-promote-pkg-libreoffice"
    );

    // Verify proposal was genuinely persisted in ProposalStore
    let store = ProposalStore::with_dir(&proposal_dir);
    let staged = store.load("prop-promote-pkg-libreoffice");
    assert!(staged.is_some());

    // Blocked credential path must exit non-zero
    let denied = tokio::process::Command::new(opener_bin)
        .args(["/etc/passwd", "--dry-run"])
        .output()
        .await?;
    assert!(!denied.status.success());

    Ok(())
}

#[tokio::test]
async fn test_phase5_isolinear_chip_binary_end_to_end() -> Result<(), Box<dyn std::error::Error>> {
    let chip_bin = env!("CARGO_BIN_EXE_isolinear-chip");
    let tmp = tempfile::tempdir()?;
    let chips_dir = tmp.path().join("installed");
    let reg_dir = tmp.path().join("registry");
    let new_chip = reg_dir.join("lcars-clock");

    // 1. Create a content-addressed screensaver chip
    let create_out = tokio::process::Command::new(chip_bin)
        .args([
            "--chips-dir",
            &chips_dir.to_string_lossy(),
            "--json",
            "create",
            "--id",
            "lcars-clock",
            "--name",
            "LCARS Clock",
            "--kind",
            "screensaver",
            "--description",
            "Minimal amber LCARS chronometer",
            "--dest",
            &new_chip.to_string_lossy(),
            "--tag",
            "lcars",
            "--content",
            "import QtQuick\nRectangle { color: \"#080604\" }\n",
        ])
        .output()
        .await?;
    assert!(
        create_out.status.success(),
        "isolinear-chip create failed: {}",
        String::from_utf8_lossy(&create_out.stderr)
    );
    let created: serde_json::Value = serde_json::from_slice(&create_out.stdout)?;
    assert_eq!(created["manifest"]["id"], "lcars-clock");
    assert_eq!(created["integrity_verified"], true);

    // 2. Search registry
    let search_out = tokio::process::Command::new(chip_bin)
        .args([
            "--chips-dir",
            &chips_dir.to_string_lossy(),
            "--registry",
            &reg_dir.to_string_lossy(),
            "--json",
            "search",
            "lcars",
        ])
        .output()
        .await?;
    assert!(search_out.status.success());
    let searched: serde_json::Value = serde_json::from_slice(&search_out.stdout)?;
    assert_eq!(searched.as_array().map(Vec::len), Some(1));

    // 3. Install from registry by id
    let install_out = tokio::process::Command::new(chip_bin)
        .args([
            "--chips-dir",
            &chips_dir.to_string_lossy(),
            "--registry",
            &reg_dir.to_string_lossy(),
            "--json",
            "install",
            "lcars-clock",
        ])
        .output()
        .await?;
    assert!(install_out.status.success());
    let installed: serde_json::Value = serde_json::from_slice(&install_out.stdout)?;
    assert_eq!(installed["installed"], true);

    // 4. List installed chips
    let list_out = tokio::process::Command::new(chip_bin)
        .args([
            "--chips-dir",
            &chips_dir.to_string_lossy(),
            "--json",
            "list",
        ])
        .output()
        .await?;
    assert!(list_out.status.success());
    let listed: serde_json::Value = serde_json::from_slice(&list_out.stdout)?;
    assert_eq!(listed.as_array().map(Vec::len), Some(1));

    Ok(())
}
