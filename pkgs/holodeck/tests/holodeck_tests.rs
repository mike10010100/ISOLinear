//! Integration and unit tests for the Holodeck engine.

use holodeck::sandbox::SandboxConfig;
use holodeck::simulation::VmTestConfig;
use std::collections::HashMap;
use std::path::PathBuf;

#[test]
fn test_sandbox_config_defaults() {
    let config = SandboxConfig::default();
    assert!(config.workspace.is_none());
    assert!(!config.network);
    assert_eq!(config.command, vec!["/bin/sh"]);
    assert!(config.env.is_empty());
}

#[test]
fn test_sandbox_config_custom() {
    let mut env = HashMap::new();
    env.insert("FOO".to_string(), "BAR".to_string());

    let config = SandboxConfig {
        workspace: Some(PathBuf::from("/tmp/test-ws")),
        network: true,
        env,
        ro_binds: vec![(PathBuf::from("/etc/hosts"), PathBuf::from("/etc/hosts"))],
        rw_binds: Vec::new(),
        command: vec!["echo".to_string(), "hello".to_string()],
    };

    assert_eq!(config.workspace, Some(PathBuf::from("/tmp/test-ws")));
    assert!(config.network);
    assert_eq!(config.env.get("FOO").map(String::as_str), Some("BAR"));
    assert_eq!(config.command.len(), 2);
}

#[test]
fn test_vm_test_config_defaults() {
    let config = VmTestConfig::default();
    assert_eq!(config.flake_ref, ".#vm");
    assert_eq!(config.timeout_secs, 60);
}
