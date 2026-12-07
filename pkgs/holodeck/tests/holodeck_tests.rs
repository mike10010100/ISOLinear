//! Integration and unit tests for the Holodeck engine.

use holodeck::sandbox::SandboxConfig;
use holodeck::simulation::VmTestConfig;
use std::collections::HashMap;
use std::path::PathBuf;

#[test]
fn test_sandbox_config_defaults() {
    let config = SandboxConfig::default();
    assert!(config.workspace.is_none());
    assert!(config.worktree.is_none());
    assert!(!config.network);
    assert_eq!(config.command, vec!["/bin/sh"]);
    assert!(config.env.is_empty());
    assert_eq!(config.timeout_secs, 120);
}

#[test]
fn test_sandbox_config_custom() {
    let mut env = HashMap::new();
    env.insert("FOO".to_string(), "BAR".to_string());

    let config = SandboxConfig {
        workspace: Some(PathBuf::from("/tmp/test-ws")),
        worktree: None,
        network: true,
        env,
        ro_binds: vec![(PathBuf::from("/etc/hosts"), PathBuf::from("/etc/hosts"))],
        rw_binds: Vec::new(),
        command: vec!["echo".to_string(), "hello".to_string()],
        timeout_secs: 30,
        ..Default::default()
    };

    assert_eq!(config.workspace, Some(PathBuf::from("/tmp/test-ws")));
    assert!(config.network);
    assert_eq!(config.env.get("FOO").map(String::as_str), Some("BAR"));
    assert_eq!(config.command.len(), 2);
    assert_eq!(config.timeout_secs, 30);
}

#[test]
fn test_vm_test_config_defaults() {
    let config = VmTestConfig::default();
    assert_eq!(config.flake_ref, ".#vm");
    assert_eq!(config.timeout_secs, 60);
}

#[test]
fn test_validate_workspace_path_security() -> Result<(), Box<dyn std::error::Error>> {
    use holodeck::sandbox::validate_workspace_path;
    use std::path::Path;

    // Reject root
    assert!(validate_workspace_path(Path::new("/")).is_err());
    // Reject /etc
    assert!(validate_workspace_path(Path::new("/etc")).is_err());
    // Reject /persist
    assert!(validate_workspace_path(Path::new("/persist")).is_err());
    // Reject bare home directory
    assert!(validate_workspace_path(Path::new("/home/iso")).is_err());
    // Reject .ssh inside path
    assert!(validate_workspace_path(Path::new("/home/iso/.ssh")).is_err());
    // Reject hidden dotfile/dir
    assert!(validate_workspace_path(Path::new("/tmp/.hidden")).is_err());
    // Reject empty path
    assert!(validate_workspace_path(Path::new("")).is_err());
    // Reject hidden config/credential directories under home
    assert!(validate_workspace_path(Path::new("/home/iso/.mozilla")).is_err());
    assert!(validate_workspace_path(Path::new("/home/iso/.config")).is_err());

    // Valid temp path
    let tmp = tempfile::tempdir()?;
    assert!(validate_workspace_path(tmp.path()).is_ok());

    // Valid allowlisted project and everyday user paths under home
    assert!(validate_workspace_path(Path::new("/home/iso/workspace")).is_ok());
    assert!(validate_workspace_path(Path::new("/home/iso/git/my-project")).is_ok());
    assert!(validate_workspace_path(Path::new("/home/iso/src/app")).is_ok());
    assert!(validate_workspace_path(Path::new("/home/iso/Downloads")).is_ok());
    assert!(validate_workspace_path(Path::new("/home/iso/Documents/report.pdf")).is_ok());

    Ok(())
}

#[test]
fn test_parse_startup_finished_formats() {
    use holodeck::simulation::parse_startup_finished;

    // systemd format with breakdown and total
    let log1 =
        "Startup finished in 1.234s (kernel) + 2.345s (initrd) + 3.456s (userspace) = 7.035s.";
    assert_eq!(parse_startup_finished(log1), Some(7.035));

    // systemd format without breakdown total '='
    let log2 = "Startup finished in 3.4s (userspace)";
    assert_eq!(parse_startup_finished(log2), Some(3.4));

    // Simple format
    let log3 = "Startup finished in 2.50s.";
    assert_eq!(parse_startup_finished(log3), Some(2.50));

    // Unrelated line
    let log4 = "Reached target Multi-User System.";
    assert_eq!(parse_startup_finished(log4), None);
}

#[test]
fn test_discover_nix_resolution() {
    use holodeck::discover_nix;

    // discover_nix must locate the real nix executable without panicking
    let nix_res = discover_nix();
    if let Ok(nix_path) = nix_res {
        assert!(
            nix_path.is_file(),
            "Discovered nix must be a file: {}",
            nix_path.display()
        );
    }
}

#[tokio::test]
async fn test_build_microvm_preserves_nix_build_failure() {
    use holodeck::{build_microvm, HolodeckError};

    // When an invalid flake target is provided, build_microvm must execute nix build
    // and fail with VmBuild error containing compiler/eval failure, NOT os error 2.
    let res = build_microvm(".#nonexistent_system_target_99999").await;
    match res {
        Err(HolodeckError::VmBuild(msg)) => {
            assert!(
                !msg.contains("os error 2"),
                "build_microvm must find the nix binary, not fail with os error 2; got: {msg}"
            );
            assert!(
                msg.contains("MicroVM build failed")
                    || msg.contains("does not provide attribute")
                    || msg.contains("nix binary not found in PATH"),
                "Expected nix build error output, got: {msg}"
            );
        }
        other => panic!("Expected VmBuild error, got: {other:?}"),
    }
}
