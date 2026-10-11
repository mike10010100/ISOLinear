//! Adversarial stress tests for Holodeck profile deserialization, schema edge cases, and CLI integration.

use isolinear_core::types::sandbox::{
    load_profile_from_file, ProfileConfig, SandboxProfilesConfig,
};
use std::io::Write;
use std::process::Command;
use tempfile::NamedTempFile;

#[test]
fn test_profile_empty_json() {
    let mut temp = NamedTempFile::new().expect("create temp file");
    temp.write_all(b"{}").expect("write json");

    let res = load_profile_from_file(temp.path(), "any_profile");
    assert!(res.is_err(), "Empty profile collection should fail lookup");
}

#[test]
fn test_profile_defaults_when_empty_object() {
    let mut temp = NamedTempFile::new().expect("create temp file");
    temp.write_all(br#"{"minimal": {}}"#).expect("write json");

    let prof = load_profile_from_file(temp.path(), "minimal")
        .expect("Minimal profile should deserialize with defaults");

    assert_eq!(prof.timeout_secs, 120, "Default timeout must be 120");
    assert!(!prof.network, "Default network must be false");
    assert!(
        prof.allowed_directories.is_empty(),
        "Default allowed directories must be empty"
    );
}

#[test]
fn test_profile_zero_and_large_timeouts() {
    let json = r#"{
        "zero": {
            "timeoutSecs": 0
        },
        "max": {
            "timeoutSecs": 18446744073709551615
        }
    }"#;
    let mut temp = NamedTempFile::new().expect("create temp file");
    temp.write_all(json.as_bytes()).expect("write json");

    let prof_zero = load_profile_from_file(temp.path(), "zero").expect("load zero");
    assert_eq!(prof_zero.timeout_secs, 0);

    let prof_max = load_profile_from_file(temp.path(), "max").expect("load max");
    assert_eq!(prof_max.timeout_secs, u64::MAX);
}

#[test]
fn test_profile_extra_unknown_fields_tolerated() {
    let json = r#"{
        "future_profile": {
            "timeoutSecs": 250,
            "allowedDirectories": ["/tmp/safe"],
            "network": true,
            "extraMetadata": "some_value",
            "futureField": 42,
            "tags": ["sandbox", "agent"]
        }
    }"#;
    let mut temp = NamedTempFile::new().expect("create temp file");
    temp.write_all(json.as_bytes()).expect("write json");

    let prof = load_profile_from_file(temp.path(), "future_profile")
        .expect("Unknown fields should not cause deserialization errors");
    assert_eq!(prof.timeout_secs, 250);
    assert!(prof.network);
    assert_eq!(prof.allowed_directories, vec!["/tmp/safe".to_string()]);
}

#[test]
fn test_profile_snake_and_camel_case_matrix() {
    let json = r#"{
        "camel": {
            "timeoutSecs": 300,
            "allowedDirectories": ["/dir1", "/dir2"]
        },
        "snake": {
            "timeout_secs": 400,
            "allowed_directories": ["/dir3"]
        },
        "mixed": {
            "timeout_secs": 500,
            "allowedDirectories": ["/dir4"]
        }
    }"#;
    let mut temp = NamedTempFile::new().expect("create temp file");
    temp.write_all(json.as_bytes()).expect("write json");

    let camel = load_profile_from_file(temp.path(), "camel").expect("load camel");
    assert_eq!(camel.timeout_secs, 300);
    assert_eq!(camel.allowed_directories, vec!["/dir1", "/dir2"]);

    let snake = load_profile_from_file(temp.path(), "snake").expect("load snake");
    assert_eq!(snake.timeout_secs, 400);
    assert_eq!(snake.allowed_directories, vec!["/dir3"]);

    let mixed = load_profile_from_file(temp.path(), "mixed").expect("load mixed");
    assert_eq!(mixed.timeout_secs, 500);
    assert_eq!(mixed.allowed_directories, vec!["/dir4"]);
}

#[test]
fn test_sandbox_profiles_config_wrapper() {
    let json = r#"{
        "dev": {
            "timeoutSecs": 300,
            "allowedDirectories": ["/tmp"],
            "network": true
        },
        "prod": {
            "timeoutSecs": 60,
            "allowedDirectories": [],
            "network": false
        }
    }"#;

    let parsed: SandboxProfilesConfig =
        serde_json::from_str(json).expect("SandboxProfilesConfig wrapper should parse map");

    assert_eq!(parsed.profiles.len(), 2);
    let dev = parsed.profiles.get("dev").expect("must contain dev");
    assert_eq!(dev.timeout_secs, 300);
    assert!(dev.network);
    assert_eq!(dev.allowed_directories, vec!["/tmp".to_string()]);
}

#[test]
fn test_profile_roundtrip_serialization() {
    let original = ProfileConfig {
        network: true,
        timeout_secs: 180,
        allowed_directories: vec!["/workspace/src".to_string(), "/tmp".to_string()],
    };

    let serialized = serde_json::to_string(&original).expect("serialize ProfileConfig");
    // Verify that serialization uses camelCase
    assert!(
        serialized.contains("timeoutSecs"),
        "Serialized json must use camelCase timeoutSecs: {serialized}"
    );
    assert!(
        serialized.contains("allowedDirectories"),
        "Serialized json must use camelCase allowedDirectories: {serialized}"
    );

    let roundtripped: ProfileConfig =
        serde_json::from_str(&serialized).expect("deserialize roundtripped ProfileConfig");

    assert_eq!(original, roundtripped);
}

#[test]
fn test_cli_execution_with_invalid_profile_name() {
    let bin_path = env!("CARGO_BIN_EXE_holodeck");

    let output = Command::new(bin_path)
        .args([
            "run",
            "--profile",
            "nonexistent_profile_adversarial_test",
            "--",
            "/bin/true",
        ])
        .output()
        .expect("Failed to execute holodeck run");

    assert!(
        !output.status.success(),
        "holodeck run with non-existent profile should exit with failure"
    );
}
