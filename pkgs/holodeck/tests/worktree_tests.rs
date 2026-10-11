//! Integration and adversarial tests for Ephemeral Git Worktree isolation in Holodeck.

use holodeck::error::HolodeckError;
use holodeck::sandbox::{run_sandbox, SandboxConfig};
use holodeck::worktree::{EphemeralWorktree, GitWorktreeConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

fn setup_test_repo() -> (TempDir, PathBuf) {
    let temp = tempfile::Builder::new()
        .prefix("holodeck-git-test-")
        .tempdir()
        .expect("Failed to create temporary git repo directory");
    let repo_path = temp.path().to_path_buf();

    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo_path)
            .output()
            .unwrap_or_else(|e| panic!("Failed to run git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git command {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run_git(&["init"]);
    run_git(&["config", "user.name", "ISOLinear Test"]);
    run_git(&["config", "user.email", "test@isolinear.local"]);

    let readme = repo_path.join("README.md");
    fs::write(&readme, "# ISOLinear Test Project\n").expect("write README");

    run_git(&["add", "README.md"]);
    run_git(&["commit", "-m", "Initial commit"]);

    (temp, repo_path)
}

#[tokio::test]
async fn test_ephemeral_worktree_lifecycle_and_diff() {
    let (_guard, repo_path) = setup_test_repo();

    let config = GitWorktreeConfig::new(&repo_path).with_capture_diff(true);
    let mut worktree = EphemeralWorktree::create(&config)
        .await
        .expect("Worktree creation must succeed");

    let worktree_dir = worktree.path().to_path_buf();
    assert!(
        worktree_dir.exists(),
        "Worktree directory must exist on disk"
    );
    assert!(
        worktree_dir.join("README.md").exists(),
        "Tracked files must be checked out in worktree"
    );

    // 1. Modify existing file
    let readme = worktree_dir.join("README.md");
    let mut content = fs::read_to_string(&readme).expect("read README");
    content.push_str("Appended modifications from agent.\n");
    fs::write(&readme, content).expect("write modified README");

    // 2. Create new untracked file in subdirectory
    let src_dir = worktree_dir.join("src");
    fs::create_dir_all(&src_dir).expect("create src dir");
    let main_rs = src_dir.join("main.rs");
    fs::write(&main_rs, "fn main() { println!(\"hello\"); }\n").expect("write main.rs");

    // 3. Clean up worktree and capture diff
    let diff = worktree
        .cleanup()
        .await
        .expect("Cleanup must succeed")
        .expect("Diff must be captured");

    assert!(
        diff.contains("Appended modifications from agent."),
        "Diff must contain modifications to README.md: {diff}"
    );
    assert!(
        diff.contains("main.rs"),
        "Diff must contain newly created src/main.rs: {diff}"
    );
    assert!(
        diff.contains("fn main()"),
        "Diff must contain code content from newly created file: {diff}"
    );

    // 4. Verify worktree is deleted from disk
    assert!(
        !worktree_dir.exists(),
        "Worktree directory must be completely removed from filesystem"
    );

    // 5. Verify git worktree list on host repo no longer references the directory
    let list_out = Command::new("git")
        .args(["-C", &repo_path.to_string_lossy(), "worktree", "list"])
        .output()
        .expect("git worktree list");
    let list_str = String::from_utf8_lossy(&list_out.stdout);
    assert!(
        !list_str.contains(&worktree_dir.to_string_lossy().to_string()),
        "Host repository worktree list must not contain pruned worktree"
    );
}

#[tokio::test]
async fn test_ephemeral_worktree_custom_commit_ish() {
    let (_guard, repo_path) = setup_test_repo();

    // Create a feature branch with a unique commit
    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo_path)
            .output()
            .unwrap_or_else(|e| panic!("Failed to run git {args:?}: {e}"));
        assert!(out.status.success());
    };

    run_git(&["checkout", "-b", "feature-x"]);
    fs::write(repo_path.join("FEATURE.md"), "Feature documentation\n").expect("write feature");
    run_git(&["add", "FEATURE.md"]);
    run_git(&["commit", "-m", "Add feature docs"]);
    run_git(&["checkout", "master"]);

    // Create worktree pointing specifically to 'feature-x'
    let config = GitWorktreeConfig::new(&repo_path).with_commit_ish("feature-x");
    let mut worktree = EphemeralWorktree::create(&config)
        .await
        .expect("Worktree creation for feature-x must succeed");

    assert!(
        worktree.path().join("FEATURE.md").exists(),
        "FEATURE.md from feature-x must be checked out in worktree"
    );

    let _ = worktree.cleanup().await;
    assert!(!worktree.path().exists());
}

#[tokio::test]
async fn test_ephemeral_worktree_security_rejections() {
    // 1. Non-existent repo directory
    let bad_config = GitWorktreeConfig::new(Path::new("/tmp/nonexistent-repo-xyz123"));
    let res = EphemeralWorktree::create(&bad_config).await;
    assert!(res.is_err());

    // 2. Forbidden system root path
    let etc_config = GitWorktreeConfig::new(Path::new("/etc"));
    let res = EphemeralWorktree::create(&etc_config).await;
    assert!(res.is_err());
    assert!(matches!(
        res.unwrap_err(),
        HolodeckError::SecurityViolation(_)
    ));

    // 3. Dangerous commit-ish with leading hyphen (flag injection)
    let (_guard, repo_path) = setup_test_repo();
    let injection_config = GitWorktreeConfig::new(&repo_path).with_commit_ish("--exec=echo-pwn");
    let res = EphemeralWorktree::create(&injection_config).await;
    assert!(res.is_err());
    assert!(matches!(
        res.unwrap_err(),
        HolodeckError::SecurityViolation(_)
    ));

    // 4. Dangerous commit-ish with shell metacharacters
    let shell_config = GitWorktreeConfig::new(&repo_path).with_commit_ish("main; rm -rf /");
    let res = EphemeralWorktree::create(&shell_config).await;
    assert!(res.is_err());
    assert!(matches!(
        res.unwrap_err(),
        HolodeckError::SecurityViolation(_)
    ));
}

#[tokio::test]
async fn test_ephemeral_worktree_drop_cleanup() {
    let (_guard, repo_path) = setup_test_repo();

    let worktree_path = {
        let config = GitWorktreeConfig::new(&repo_path);
        let worktree = EphemeralWorktree::create(&config)
            .await
            .expect("Worktree creation");
        let path = worktree.path().to_path_buf();
        assert!(path.exists());
        path
        // worktree drops here without explicit cleanup()
    };

    // Give synchronous drop command a moment to complete
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    assert!(
        !worktree_path.exists(),
        "Worktree must be deleted on Drop without explicit cleanup"
    );

    let list_out = Command::new("git")
        .args(["-C", &repo_path.to_string_lossy(), "worktree", "list"])
        .output()
        .expect("git worktree list");
    let list_str = String::from_utf8_lossy(&list_out.stdout);
    assert!(!list_str.contains(&worktree_path.to_string_lossy().to_string()));
}

#[tokio::test]
async fn test_sandbox_config_mutual_exclusion() {
    let (_guard, repo_path) = setup_test_repo();

    let config = SandboxConfig {
        workspace: Some(PathBuf::from("/tmp/manual-ws")),
        worktree: Some(GitWorktreeConfig::new(&repo_path)),
        ..Default::default()
    };

    let res = run_sandbox(config).await;
    assert!(res.is_err());
    match res.unwrap_err() {
        HolodeckError::InvalidConfig(msg) => {
            assert!(msg.contains("Cannot specify both 'workspace' and 'worktree'"));
        }
        other => panic!("Expected InvalidConfig error, got: {other:?}"),
    }
}

#[test]
fn test_cli_worktree_flags_parsing() {
    let bin_path = env!("CARGO_BIN_EXE_holodeck");

    // 1. holodeck run --help documents --worktree, --worktree-ref, --worktree-diff
    let output = Command::new(bin_path)
        .args(["run", "--help"])
        .output()
        .expect("Failed to execute holodeck run --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--worktree"));
    assert!(stdout.contains("--worktree-ref"));
    assert!(stdout.contains("--worktree-diff"));

    // 2. Conflicting flags: --workspace and --worktree together fail argument parsing
    let output = Command::new(bin_path)
        .args([
            "run",
            "--workspace",
            "/tmp/ws",
            "--worktree",
            "/tmp/repo",
            "--",
            "/bin/true",
        ])
        .output()
        .expect("Failed to run conflicting flags");
    assert!(
        !output.status.success(),
        "Specifying both --workspace and --worktree must exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot be used with") || stderr.contains("conflicts with"),
        "stderr must explain argument conflict, got: {stderr}"
    );

    // 3. Dependent flag: --worktree-ref without --worktree fails argument parsing
    let output = Command::new(bin_path)
        .args(["run", "--worktree-ref", "main", "--", "/bin/true"])
        .output()
        .expect("Failed to run dependent flag without parent");
    assert!(
        !output.status.success(),
        "--worktree-ref without --worktree must exit non-zero"
    );
}
