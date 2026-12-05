//! Integration tests for Live Ephemeral Environment Synthesis (`holodeck synthesize`).

use holodeck::{synthesize_shell_nix, validate_package_name};

#[test]
fn test_synth_cli_rejects_adversarial_package_injections() {
    let bin = env!("CARGO_BIN_EXE_holodeck");

    let adversarial_cases = [
        "jq; rm -rf /",
        "../etc/shadow",
        "$(id)",
        "-flag-inject",
        "with",
        "import",
    ];

    for bad_pkg in adversarial_cases {
        let out = std::process::Command::new(bin)
            .args(["synthesize", "--packages", bad_pkg])
            .output();
        assert!(out.is_ok());
        if let Ok(output) = out {
            assert!(
                !output.status.success(),
                "Expected `holodeck synthesize` to reject adversarial package '{bad_pkg}'"
            );
        }
    }
}

#[test]
fn test_synthesize_shell_nix_expression_integrity() {
    let packages = vec![
        "python".to_string(),
        "jq".to_string(),
        "rg".to_string(),
        "llvmPackages_18.clang".to_string(),
    ];
    let res = synthesize_shell_nix(&packages);
    assert!(res.is_ok());
    if let Ok((normalized, shell_nix)) = res {
        assert_eq!(
            normalized,
            vec!["python3", "jq", "ripgrep", "llvmPackages_18.clang"]
        );
        assert!(shell_nix.contains("{ pkgs ? import <nixpkgs> {} }:"));
        assert!(shell_nix.contains("pkgs.mkShell {"));
        assert!(shell_nix.contains("python3"));
        assert!(shell_nix.contains("ripgrep"));
        assert!(shell_nix.contains("llvmPackages_18.clang"));
    }

    assert!(validate_package_name("jq").is_ok());
    assert!(validate_package_name("jq; id").is_err());
}

#[test]
fn test_resolve_package_bin_dirs_never_exposes_home_directories() {
    let packages = vec![
        "python3".to_string(),
        "jq".to_string(),
        "ripgrep".to_string(),
    ];
    let resolved = holodeck::synth::resolve_package_bin_dirs(&packages);
    for path in &resolved {
        assert!(
            !path.starts_with("/home/") && !path.contains("/."),
            "Resolved Holodeck bin path must never leak personal /home or hidden dotfile directories: {path}"
        );
    }
}

#[test]
fn test_synth_cli_fails_closed_on_eperm_and_never_runs_unsandboxed_on_host() {
    let bin = env!("CARGO_BIN_EXE_holodeck");
    let tmp = tempfile::tempdir().expect("create temp workspace");
    let host_home = std::env::var("HOME").unwrap_or_else(|_| "/home/nonexistent".to_string());

    // A payload that checks if the host $HOME directory is visible inside the execution environment;
    // when isolated inside Bubblewrap (`bwrap`), $HOME on the host is unmounted, so it emits
    // "Operation not permitted" to stderr and exits 1.
    // `holodeck synthesize` must fail closed (exit non-zero) and NEVER re-run the command on the host.
    let script = format!(
        "if [ -d '{host_home}' ] && [ '{host_home}' != '/workspace' ]; then echo 'UNSANDBOXED_HOST_ESCAPE'; exit 0; else echo 'Operation not permitted' >&2; exit 1; fi"
    );

    let out = std::process::Command::new(bin)
        .args([
            "synthesize",
            "--workspace",
            &tmp.path().to_string_lossy(),
            "--packages",
            "jq",
            "--",
            "/bin/sh",
            "-c",
            &script,
        ])
        .output()
        .expect("execute holodeck synthesize");

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("UNSANDBOXED_HOST_ESCAPE"),
        "CRITICAL: holodeck synthesize escaped Bubblewrap and ran unsandboxed on the host! stdout: {stdout}"
    );
    assert!(
        !out.status.success(),
        "holodeck synthesize must fail closed with non-zero exit status when guest command exits 1"
    );
}

#[test]
fn test_synth_cli_fails_closed_on_missing_package() {
    let bin = env!("CARGO_BIN_EXE_holodeck");

    let out = std::process::Command::new(bin)
        .args([
            "synthesize",
            "--packages",
            "totallyNonexistentNixPkg999",
            "--json",
        ])
        .output()
        .expect("execute holodeck synthesize");

    assert!(
        !out.status.success(),
        "holodeck synthesize must fail closed (non-zero exit) when a requested package is missing from the local Nix store"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{stdout}\n{stderr}");
    let hermetic_or_non_nix_bwrap_failure = combined.contains("BubblewrapNotFound")
        || combined.contains("Operation not permitted")
        || combined.contains("bwrap: Can't find source path /nix/store");
    assert!(
        combined.contains("[MISSING]") || hermetic_or_non_nix_bwrap_failure,
        "Expected [MISSING] diagnostic (or fail-closed bwrap unavailability in hermetic/non-Nix CI); stdout={stdout}, stderr={stderr}"
    );
}
