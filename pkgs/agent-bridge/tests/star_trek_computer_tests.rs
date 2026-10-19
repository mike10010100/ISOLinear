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
