//! Stress tests for `isolinear-core` workspace path validation.
//! Empirically verifies security defenses against symlink traversal attacks,
//! forbidden system roots, hidden files, empty paths, and boundary violations.

use isolinear_core::error::IsolinearError;
use isolinear_core::path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn test_empty_and_whitespace_paths_rejected() {
    assert!(validate_workspace_path(Path::new("")).is_err());
    assert!(validate_workspace_path_str("").is_err());
}

#[test]
fn test_forbidden_system_roots_directly_rejected() {
    let forbidden_roots = [
        "/",
        "/root",
        "/boot",
        "/etc",
        "/sys",
        "/proc",
        "/dev",
        "/run",
        "/persist",
        "/persist/var/lib/isolinear",
        "/etc/shadow",
        "/etc/nixos",
        "/root/.ssh",
    ];

    for root in forbidden_roots {
        let res = validate_workspace_path(Path::new(root));
        assert!(
            res.is_err(),
            "Forbidden root '{root}' must be rejected, got: {res:?}"
        );
        match res.unwrap_err() {
            IsolinearError::SecurityViolation(msg) => {
                assert!(
                    msg.contains("protected host system path")
                        || msg.contains("outside allowed development directories"),
                    "Unexpected error message for '{root}': {msg}"
                );
            }
            other => panic!("Expected SecurityViolation for '{root}', got: {other:?}"),
        }
    }
}

#[test]
#[cfg(unix)]
fn test_symlink_traversal_to_persist_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");

    // 1. Symlink pointing to /persist directly
    let link_to_persist = temp.path().join("link_to_persist");
    let _ = std::os::unix::fs::symlink("/persist", &link_to_persist);
    let res = validate_workspace_path(&link_to_persist);
    assert!(
        res.is_err(),
        "Symlink pointing to /persist must be rejected, got: {res:?}"
    );

    // 2. Symlink pointing to /persist/var/lib/isolinear
    let link_to_persist_sub = temp.path().join("link_to_persist_sub");
    let _ = std::os::unix::fs::symlink("/persist/var/lib/isolinear", &link_to_persist_sub);
    let res = validate_workspace_path(&link_to_persist_sub);
    assert!(
        res.is_err(),
        "Symlink pointing to /persist subpath must be rejected, got: {res:?}"
    );
}

#[test]
#[cfg(unix)]
fn test_symlink_traversal_to_etc_and_sensitive_dirs_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");

    let targets = [
        "/etc",
        "/etc/passwd",
        "/root",
        "/boot",
        "/sys",
        "/proc",
        "/dev",
        "/run",
    ];

    for target in targets {
        let link_name = format!(
            "link_to_{}",
            target.trim_start_matches('/').replace('/', "_")
        );
        let link_path = temp.path().join(&link_name);
        let _ = std::os::unix::fs::symlink(target, &link_path);

        let res = validate_workspace_path(&link_path);
        assert!(
            res.is_err(),
            "Symlink to '{target}' must be rejected, got: {res:?}"
        );
    }
}

#[test]
#[cfg(unix)]
fn test_dangling_symlink_to_etc_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");
    let dangling_etc_link = temp.path().join("dangling_link_to_etc_secret");
    let _ = std::os::unix::fs::symlink("/etc/nonexistent_secrets.conf", &dangling_etc_link);

    let res = validate_workspace_path(&dangling_etc_link);
    assert!(
        res.is_err(),
        "Dangling symlink pointing to /etc/nonexistent_secrets.conf must be rejected, got: {res:?}"
    );
}

#[test]
#[cfg(unix)]
fn test_multi_hop_symlink_traversal_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");

    // hop1 -> hop2 -> /etc
    let hop2 = temp.path().join("hop2");
    let _ = std::os::unix::fs::symlink("/etc", &hop2);

    let hop1 = temp.path().join("hop1");
    let _ = std::os::unix::fs::symlink(&hop2, &hop1);

    let res = validate_workspace_path(&hop1);
    assert!(
        res.is_err(),
        "Multi-hop symlink to /etc must be rejected, got: {res:?}"
    );
}

#[test]
#[cfg(unix)]
fn test_symlink_to_credential_dirs_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");

    // Create a mock .ssh directory
    let mock_ssh = temp.path().join("mock_ssh_target");
    fs::create_dir_all(&mock_ssh).expect("Failed to create mock ssh dir");

    let ssh_link = temp.path().join(".ssh");
    let _ = std::os::unix::fs::symlink(&mock_ssh, &ssh_link);

    let res = validate_workspace_path(&ssh_link);
    assert!(
        res.is_err(),
        "Symlink named .ssh must be rejected, got: {res:?}"
    );

    // Link pointing to a directory named .ssh
    let real_ssh_dir = temp.path().join(".ssh");
    let pointer_to_ssh = temp.path().join("workspace_pointing_to_ssh");
    let _ = std::os::unix::fs::symlink(&real_ssh_dir, &pointer_to_ssh);
    let res = validate_workspace_path(&pointer_to_ssh);
    assert!(
        res.is_err(),
        "Path resolving to .ssh must be rejected, got: {res:?}"
    );
}

#[test]
#[cfg(unix)]
fn test_symlink_loop_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");
    let loop_a = temp.path().join("loop_a");
    let loop_b = temp.path().join("loop_b");

    let _ = std::os::unix::fs::symlink(&loop_b, &loop_a);
    let _ = std::os::unix::fs::symlink(&loop_a, &loop_b);

    let res = validate_workspace_path(&loop_a);
    assert!(
        res.is_err(),
        "Symlink loop must be rejected with error, got: {res:?}"
    );
}

#[test]
fn test_hidden_components_policy() {
    let temp = tempdir().expect("Failed to create tempdir");

    // 1. .ssh, .gnupg, .aws, secrets anywhere in path rejected
    for sensitive in [".ssh", ".gnupg", ".aws", "secrets"] {
        let sensitive_path = temp.path().join(sensitive);
        fs::create_dir_all(&sensitive_path).expect("Failed to create sensitive dir");
        let res = validate_workspace_path(&sensitive_path);
        assert!(
            res.is_err(),
            "Path containing '{sensitive}' must be rejected, got: {res:?}"
        );
    }

    // 2. Hidden dotfiles in /tmp (like .env, .git, .bashrc) must be rejected
    for hidden in [".env", ".git", ".bashrc", ".config"] {
        let hidden_file = temp.path().join(hidden);
        fs::write(&hidden_file, "data").expect("Failed to write hidden file");
        let res = validate_workspace_path(&hidden_file);
        assert!(
            res.is_err(),
            "Hidden file '{hidden}' in tmp must be rejected, got: {res:?}"
        );
    }

    // 3. Dot-tmp prefix under tmpfs IS explicitly allowed for ephemeral sandboxes
    let valid_dot_tmp = temp.path().join(".tmp-sandbox-session-abc");
    fs::create_dir_all(&valid_dot_tmp).expect("Failed to create dot tmp dir");
    let res = validate_workspace_path(&valid_dot_tmp);
    assert!(
        res.is_ok(),
        "Dot-tmp directory under tempdir must be allowed, got: {res:?}"
    );
}

#[test]
fn test_nonexistent_paths_resolution_and_security() {
    let temp = tempdir().expect("Failed to create tempdir");

    // 1. Non-existent path under valid temp directory is allowed
    let valid_nonexistent = temp.path().join("new_workspace").join("src");
    let res = validate_workspace_path(&valid_nonexistent);
    assert!(
        res.is_ok(),
        "Non-existent path under valid temp dir should resolve through parent: {res:?}"
    );

    // 2. Non-existent path under forbidden system root (/etc/nonexistent) is rejected
    let forbidden_nonexistent = Path::new("/etc/some_new_config_file");
    let res = validate_workspace_path(forbidden_nonexistent);
    assert!(
        res.is_err(),
        "Non-existent path under /etc must be rejected, got: {res:?}"
    );

    // 3. Non-existent path with parent traversal to /etc (/tmp/nonexistent/../../etc/passwd)
    let traversal_nonexistent = Path::new("/tmp/nonexistent_xyz/../../etc/passwd");
    let res = validate_workspace_path(traversal_nonexistent);
    assert!(
        res.is_err(),
        "Traversal to /etc via non-existent component must be rejected, got: {res:?}"
    );

    // 4. Non-existent path in unauthorized directory (/var/log/my_workspace)
    let unauthorized_nonexistent = Path::new("/var/log/my_workspace/sub");
    let res = validate_workspace_path(unauthorized_nonexistent);
    assert!(
        res.is_err(),
        "Non-existent path in unauthorized root must be rejected, got: {res:?}"
    );
}

#[test]
#[cfg(unix)]
fn test_nonexistent_path_through_symlink_to_persist_rejected() {
    let temp = tempdir().expect("Failed to create tempdir");

    // Create a symlink in temp pointing to /persist
    let link_to_persist = temp.path().join("symlink_persist");
    let _ = std::os::unix::fs::symlink("/persist", &link_to_persist);

    // Request non-existent child inside that symlink
    let child_nonexistent = link_to_persist.join("nonexistent_subfile");
    let res = validate_workspace_path(&child_nonexistent);
    assert!(
        res.is_err(),
        "Non-existent path through symlink to /persist must be rejected, got: {res:?}"
    );
}

#[test]
fn test_user_home_allowed_and_disallowed_subdirectories() {
    // Test helper functions directly
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/workspace/app"
    )));
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/git/my-repo"
    )));
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/src/daemon"
    )));
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/projects/tool"
    )));
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/dev/test"
    )));
    assert!(is_within_allowed_project_dir(Path::new(
        "/home/iso/code/rust"
    )));

    // Disallowed user directories
    assert!(!is_within_allowed_project_dir(Path::new("/home/iso")));
    assert!(!is_within_allowed_project_dir(Path::new(
        "/home/iso/Downloads"
    )));
    assert!(!is_within_allowed_project_dir(Path::new(
        "/home/iso/Desktop"
    )));
    assert!(!is_within_allowed_project_dir(Path::new(
        "/home/iso/Documents"
    )));
    assert!(!is_within_allowed_project_dir(Path::new(
        "/home/iso/.config"
    )));
    assert!(!is_within_allowed_project_dir(Path::new("/home")));
}

#[test]
fn test_is_temp_path() {
    assert!(is_temp_path(Path::new("/tmp/foo")));
    assert!(is_temp_path(Path::new("/var/tmp/bar")));
    assert!(is_temp_path(Path::new("/build/out")));
    assert!(!is_temp_path(Path::new("/home/iso/workspace")));
    assert!(!is_temp_path(Path::new("/etc")));
    assert!(!is_temp_path(Path::new("/persist")));
}
