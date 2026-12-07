//! Integration tests for Phase 3 Holodeck upgrades:
//! - Resource containment (`ResourceLimits`) & bounded output truncation
//! - Flake-pinned Nix synthesis (`synthesize_flake_nix`) and ref validation

use holodeck::sandbox::{run_sandbox, ResourceLimits, SandboxConfig};
use holodeck::synth::{synthesize_flake_nix, validate_nixpkgs_flake_ref};

#[test]
fn test_flake_pinned_synthesis_and_ref_validation() -> Result<(), Box<dyn std::error::Error>> {
    let flake = synthesize_flake_nix(
        &["python3".to_string(), "jq".to_string()],
        "github:NixOS/nixpkgs/nixos-unstable",
    )?;
    assert!(flake.contains("inputs.nixpkgs.url = \"github:NixOS/nixpkgs/nixos-unstable\";"));
    assert!(flake.contains("python3"));
    assert!(flake.contains("jq"));

    for bad_ref in [
        "",
        "-evil-flag",
        "nixpkgs\"; shellHook = \"id",
        "nixpkgs; rm -rf /",
        "$(whoami)",
    ] {
        assert!(
            validate_nixpkgs_flake_ref(bad_ref).is_err(),
            "Flake ref '{bad_ref}' should be rejected"
        );
    }

    let limits = ResourceLimits::default();
    assert!(!limits.has_rlimits());
    let capped = ResourceLimits {
        max_memory_mb: Some(256),
        ..Default::default()
    };
    assert!(capped.has_rlimits());
    Ok(())
}

#[tokio::test]
async fn test_bounded_output_streaming_truncates_large_stdout() {
    // Only assert live execution if bwrap works in this environment (Nix build sandboxes disallow userns)
    let probe = SandboxConfig {
        command: vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "echo ok".to_string(),
        ],
        timeout_secs: 15,
        ..Default::default()
    };
    let Ok(probe_out) = run_sandbox(probe).await else {
        return;
    };
    if probe_out.exit_code != 0 {
        return;
    }

    // Generate ~64 KiB of output while capping capture at 2048 bytes
    let cfg = SandboxConfig {
        command: vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "i=0; while [ \"$i\" -lt 1000 ]; do printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\\n'; i=$((i+1)); done".to_string(),
        ],
        timeout_secs: 20,
        limits: ResourceLimits {
            max_output_bytes: 2048,
            max_memory_mb: Some(512),
            max_cpu_secs: Some(10),
            max_pids: Some(64),
        },
        ..Default::default()
    };

    let out = run_sandbox(cfg).await.expect("sandbox must succeed");
    assert_eq!(out.exit_code, 0);
    assert!(out.stdout_truncated, "Expected stdout_truncated=true");
    assert!(out.stdout.contains("[stdout truncated at resource limit]"));
    assert!(out.stdout.len() < 4096);
}

#[tokio::test]
async fn test_ro_bind_inside_workspace_is_not_overmounted_by_workspace_bind(
) -> Result<(), Box<dyn std::error::Error>> {
    let probe = SandboxConfig {
        command: vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "echo ok".to_string(),
        ],
        timeout_secs: 15,
        ..Default::default()
    };
    let Ok(probe_out) = run_sandbox(probe).await else {
        return Ok(());
    };
    if probe_out.exit_code != 0 {
        return Ok(());
    }

    let tmp = tempfile::tempdir()?;
    let payload = tmp.path().join("payload.txt");
    std::fs::write(&payload, "stardate-47634-verified\n")?;

    let cfg = SandboxConfig {
        ro_binds: vec![(payload, std::path::PathBuf::from("/workspace/payload.txt"))],
        command: vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "cat /workspace/payload.txt".to_string(),
        ],
        timeout_secs: 15,
        ..Default::default()
    };

    let out = run_sandbox(cfg).await?;
    assert_eq!(out.exit_code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("stardate-47634-verified"),
        "Expected ro_bind inside /workspace to remain visible, got stdout='{}' stderr='{}'",
        out.stdout,
        out.stderr
    );
    Ok(())
}
