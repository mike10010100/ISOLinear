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
