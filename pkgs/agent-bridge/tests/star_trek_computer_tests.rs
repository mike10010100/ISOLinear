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

    // 8. Regression test: `run --prompt "Fix memory leak in <repo>"` stages a valid
    // unified diff with leading context spaces preserved, and `"Computer, engage"` applies it cleanly.
    std::fs::write(
        &main_cpp,
        "#include <iostream>\n\nint main() {\n    int* buffer = new int[1024]; // Simulated leak\n    std::cout << \"Processing frame...\" << std::endl;\n    return 0;\n}\n",
    )?;
    let stage_out = tokio::process::Command::new(bin_path)
        .args([
            "run",
            "--heuristic-only",
            "--prompt",
            &format!("Fix memory leak in {}", repo_dir.to_string_lossy()),
        ])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(stage_out.status.success());

    let engage_out = tokio::process::Command::new(bin_path)
        .args(["run", "--heuristic-only", "--prompt", "Computer, engage"])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(engage_out.status.success());

    let after_engage = std::fs::read_to_string(&main_cpp)?;
    assert!(
        after_engage.contains("std::vector<int> buffer(1024);"),
        "Expected 'Computer, engage' to apply staged unified diff cleanly, got:\n{after_engage}"
    );

    // 9. Exercise `isolinear-agent triage` and `apply --action restart_systemd_unit`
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
async fn test_scenario_a_offline_truthfulness_and_workspace_switch_routing(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let proposal_dir = tmp.path().join("proposals");
    let session_file = tmp.path().join("session.json");
    let dead_socket = tmp.path().join("nonexistent-sensor.sock");
    let bin_path = env!("CARGO_BIN_EXE_isolinear-agent");

    // 1. Offline Scenario A must NOT fabricate PASSED / 3.4s; must report UNVERIFIED
    let scen_a = tokio::process::Command::new(bin_path)
        .args([
            "run",
            "--heuristic-only",
            "--prompt",
            "Computer, enable docker service",
        ])
        .env("XDG_RUNTIME_DIR", tmp.path())
        .env("ISOLINEAR_PROPOSAL_DIR", &proposal_dir)
        .env("ISOLINEAR_SESSION_FILE", &session_file)
        .env("SENSOR_ARRAY_SOCKET", &dead_socket)
        .output()
        .await?;
    assert!(scen_a.status.success());
    let scen_a_stdout = String::from_utf8_lossy(&scen_a.stdout);
    assert!(
        scen_a_stdout.contains("\"status\":\"unverified\""),
        "Offline Scenario A must emit unverified card, got:\n{scen_a_stdout}"
    );
    assert!(
        !scen_a_stdout.contains("\"status\":\"passed\""),
        "Offline Scenario A must never fabricate PASSED status, got:\n{scen_a_stdout}"
    );

    // 2. apply_system_change against an invalid/non-allowlisted target must report SKIPPED, not SUCCESS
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
