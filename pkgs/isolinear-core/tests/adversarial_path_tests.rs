//! Comprehensive adversarial stress tests for `isolinear-core::path::validate_workspace_path`.
//! Designed by Empirical Challenger to probe edge cases, evasion vectors, and bypass scenarios.

use isolinear_core::error::IsolinearError;
use isolinear_core::path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

#[test]
fn test_adversarial_dangling_symlink_matrix() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    // 1. Dangling relative symlink within same dir
    let link_dangling_rel = base.join("link_dangling_rel");
    let _ = std::os::unix::fs::symlink("target_does_not_exist", &link_dangling_rel);
    let res = validate_workspace_path(&link_dangling_rel);
    assert!(
        res.is_err(),
        "Dangling relative symlink must be rejected, got: {res:?}"
    );

    // 2. Dangling relative symlink stepping up: ../nonexistent
    let link_dangling_parent = base.join("link_dangling_parent");
    let _ = std::os::unix::fs::symlink("../nonexistent_sibling_dir", &link_dangling_parent);
    let res = validate_workspace_path(&link_dangling_parent);
    assert!(
        res.is_err(),
        "Dangling relative parent symlink must be rejected, got: {res:?}"
    );

    // 3. Dangling absolute symlink to /persist (unmounted)
    let link_persist = base.join("link_persist_unmounted");
    let _ = std::os::unix::fs::symlink("/persist/nonexistent_sub/file", &link_persist);
    let res = validate_workspace_path(&link_persist);
    assert!(
        res.is_err(),
        "Dangling symlink to /persist subpath must be rejected, got: {res:?}"
    );

    // 4. Dangling absolute symlink to /etc
    let link_etc = base.join("link_etc_nonexistent");
    let _ = std::os::unix::fs::symlink("/etc/nonexistent_config.json", &link_etc);
    let res = validate_workspace_path(&link_etc);
    assert!(
        res.is_err(),
        "Dangling symlink to /etc must be rejected, got: {res:?}"
    );

    // 5. Dangling absolute symlink to /root
    let link_root = base.join("link_root_nonexistent");
    let _ = std::os::unix::fs::symlink("/root/super_secret", &link_root);
    let res = validate_workspace_path(&link_root);
    assert!(
        res.is_err(),
        "Dangling symlink to /root must be rejected, got: {res:?}"
    );

    // 6. Chain of dangling symlinks: link_a -> link_b -> nonexistent
    let link_b = base.join("link_b");
    let _ = std::os::unix::fs::symlink("nowhere_to_be_found", &link_b);
    let link_a = base.join("link_a");
    let _ = std::os::unix::fs::symlink(&link_b, &link_a);
    let res = validate_workspace_path(&link_a);
    assert!(
        res.is_err(),
        "Chain of dangling symlinks must be rejected, got: {res:?}"
    );

    // 7. Requesting child path under a dangling symlink: link_dangling/child/file.txt
    let child_under_dangling = link_dangling_rel.join("sub").join("file.txt");
    let res = validate_workspace_path(&child_under_dangling);
    assert!(
        res.is_err(),
        "Child path under dangling symlink must be rejected, got: {res:?}"
    );
}

#[test]
fn test_adversarial_symlink_loop_matrix() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    // 1. Direct self-referencing symlink: loop_self -> loop_self
    let loop_self = base.join("loop_self");
    let _ = std::os::unix::fs::symlink(&loop_self, &loop_self);
    let res = validate_workspace_path(&loop_self);
    assert!(
        res.is_err(),
        "Self-referencing symlink must be rejected, got: {res:?}"
    );

    // 2. 2-node cycle: loop_1 <-> loop_2
    let loop_1 = base.join("loop_1");
    let loop_2 = base.join("loop_2");
    let _ = std::os::unix::fs::symlink(&loop_2, &loop_1);
    let _ = std::os::unix::fs::symlink(&loop_1, &loop_2);
    let res = validate_workspace_path(&loop_1);
    assert!(
        res.is_err(),
        "2-node symlink cycle must be rejected, got: {res:?}"
    );

    // 3. 5-node cycle: c0 -> c1 -> c2 -> c3 -> c4 -> c0
    let mut cycle_nodes = Vec::new();
    for i in 0..5 {
        cycle_nodes.push(base.join(format!("cycle_{i}")));
    }
    for i in 0..5 {
        let next_idx = (i + 1) % 5;
        let _ = std::os::unix::fs::symlink(&cycle_nodes[next_idx], &cycle_nodes[i]);
    }
    let res = validate_workspace_path(&cycle_nodes[0]);
    assert!(
        res.is_err(),
        "5-node symlink cycle must be rejected, got: {res:?}"
    );

    // 4. Relative self loop: rel_loop -> ./rel_loop
    let rel_loop = base.join("rel_loop");
    let _ = std::os::unix::fs::symlink("./rel_loop", &rel_loop);
    let res = validate_workspace_path(&rel_loop);
    assert!(
        res.is_err(),
        "Relative self loop must be rejected, got: {res:?}"
    );

    // 5. Deep chain of 45 symlinks (exceeding MAX_SYMLINK_HOPS = 40)
    let real_target = base.join("real_target_file.txt");
    fs::write(&real_target, "hello").unwrap();

    let mut chain = Vec::new();
    for i in 0..45 {
        chain.push(base.join(format!("hop_{i}")));
    }
    let _ = std::os::unix::fs::symlink(&real_target, &chain[44]);
    for i in (0..44).rev() {
        let _ = std::os::unix::fs::symlink(&chain[i + 1], &chain[i]);
    }
    let res = validate_workspace_path(&chain[0]);
    assert!(
        res.is_err(),
        "Chain exceeding 40 hops must be rejected as loop, got: {res:?}"
    );

    // 6. Chain of 10 symlinks resolving to valid file (<= 40 hops) -> should succeed
    let mut short_chain = Vec::new();
    for i in 0..10 {
        short_chain.push(base.join(format!("short_hop_{i}")));
    }
    let _ = std::os::unix::fs::symlink(&real_target, &short_chain[9]);
    for i in (0..9).rev() {
        let _ = std::os::unix::fs::symlink(&short_chain[i + 1], &short_chain[i]);
    }
    let res = validate_workspace_path(&short_chain[0]);
    assert!(
        res.is_ok(),
        "Valid 10-hop symlink chain within tempdir must succeed, got: {res:?}"
    );
}

#[test]
fn test_adversarial_parent_traversal_and_root_escape() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    // 1. /tmp/.../../../../../etc/passwd traversal
    let escape_etc = base.join("../../../../../../../../etc/passwd");
    let res = validate_workspace_path(&escape_etc);
    assert!(
        res.is_err(),
        "Parent traversal to /etc/passwd must be rejected, got: {res:?}"
    );

    // 2. Traversal to /persist
    let escape_persist = base.join("../../../../../../../../persist");
    let res = validate_workspace_path(&escape_persist);
    assert!(
        res.is_err(),
        "Parent traversal to /persist must be rejected, got: {res:?}"
    );

    // 3. Traversal resolving to root '/'
    let escape_root = base.join("../../../../../../../..");
    let res = validate_workspace_path(&escape_root);
    assert!(
        res.is_err(),
        "Parent traversal resolving to '/' must be rejected, got: {res:?}"
    );

    // 4. Traversal through relative symlink: symlink pointing to ../../../etc
    let sub = base.join("sub_dir");
    fs::create_dir_all(&sub).unwrap();
    let escape_symlink = sub.join("link_up_to_etc");
    let _ = std::os::unix::fs::symlink("../../../../../../../etc", &escape_symlink);
    let res = validate_workspace_path(&escape_symlink);
    assert!(
        res.is_err(),
        "Symlink traversing up to /etc must be rejected, got: {res:?}"
    );

    // 5. Symlink pointing to valid temp directory, followed by /../../etc
    let valid_sub = base.join("valid_sub");
    fs::create_dir_all(&valid_sub).unwrap();
    let link_to_sub = base.join("link_to_sub");
    let _ = std::os::unix::fs::symlink(&valid_sub, &link_to_sub);

    let sneaky_path = link_to_sub.join("../../../../../../../etc/hosts");
    let res = validate_workspace_path(&sneaky_path);
    assert!(
        res.is_err(),
        "Path escaping parent after symlink resolution must be rejected, got: {res:?}"
    );
}

#[test]
fn test_adversarial_sensitive_components_and_dotfiles() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    // 1. Sensitive components at various depths
    let sensitive_names = [".ssh", ".gnupg", ".aws", "secrets"];
    for name in sensitive_names {
        // Deeply nested
        let nested = base.join("a").join("b").join(name).join("c");
        let res = validate_workspace_path(&nested);
        assert!(
            res.is_err(),
            "Nested sensitive component '{name}' must be rejected, got: {res:?}"
        );

        // Symlink with innocent name pointing to sensitive directory
        let real_sensitive = base.join(format!("real_{name}"));
        fs::create_dir_all(&real_sensitive).unwrap();
        let target_with_name = real_sensitive.join(name);
        fs::create_dir_all(&target_with_name).unwrap();

        let innocent_link = base.join(format!("innocent_link_{name}"));
        let _ = std::os::unix::fs::symlink(&target_with_name, &innocent_link);
        let res = validate_workspace_path(&innocent_link);
        assert!(
            res.is_err(),
            "Symlink resolving to component '{name}' must be rejected, got: {res:?}"
        );
    }

    // 2. Hidden dotfiles in /tmp that are NOT .tmp*
    let hidden_files = [".hidden", ".env", ".bashrc", ".profile", ".git", ".config"];
    for hidden in hidden_files {
        let p = base.join(hidden);
        let res = validate_workspace_path(&p);
        assert!(
            res.is_err(),
            "Hidden file '{hidden}' in tmp must be rejected, got: {res:?}"
        );
    }

    // 3. Allowed .tmp prefix under tmpfs
    let allowed_dot_tmps = [
        ".tmp",
        ".tmp-test",
        ".tmp_session",
        ".tmp123456",
        ".tmp/workspace",
    ];
    for dot_tmp in allowed_dot_tmps {
        let p = base.join(dot_tmp);
        // Ensure directory exists so canonicalize works
        fs::create_dir_all(&p).unwrap();
        let res = validate_workspace_path(&p);
        assert!(
            res.is_ok(),
            "Allowed .tmp prefix '{dot_tmp}' in tmpfs should succeed, got: {res:?}"
        );
    }
}

#[test]
fn test_adversarial_allowlist_enforcement() {
    // 1. Host system directories, bare home root, and hidden config/credential directories
    let unauthorized_dirs = [
        "/var/log",
        "/opt",
        "/srv",
        "/usr",
        "/usr/local",
        "/usr/bin",
        "/home",
        "/home/iso",
        "/home/iso/.config",
        "/home/iso/.ssh",
        "/home/iso/.mozilla",
        "/home/iso/Downloads/secrets",
        "/home/iso/Documents/keyrings",
    ];

    for unauthorized in unauthorized_dirs {
        let res = validate_workspace_path(Path::new(unauthorized));
        assert!(
            res.is_err(),
            "Unauthorized directory '{unauthorized}' must be rejected, got: {res:?}"
        );
    }

    // 2. Allowed operator user & project directories
    let allowed_subdirs = [
        "workspace",
        "src",
        "git",
        "projects",
        "dev",
        "code",
        "Downloads",
        "Documents",
        "Desktop",
        "Pictures",
        "Videos",
        "Music",
        "Public",
        "Templates",
    ];
    for sub in allowed_subdirs {
        let p = PathBuf::from(format!("/home/iso/{sub}/item"));
        assert!(
            is_within_allowed_project_dir(&p),
            "Directory '/home/iso/{sub}/item' must be recognized as allowed operator dir"
        );
    }
}

#[test]
fn test_adversarial_whitespace_and_null_edge_cases() {
    // Empty strings and whitespace
    let edge_strings = ["", " ", "  ", "\t", "\n", " \t \n "];
    for s in edge_strings {
        assert!(
            validate_workspace_path(Path::new(s)).is_err(),
            "Empty or whitespace string '{s:?}' must be rejected"
        );
        assert!(
            validate_workspace_path_str(s).is_err(),
            "validate_workspace_path_str('{s:?}') must be rejected"
        );
    }

    // Bare root '/'
    assert!(validate_workspace_path(Path::new("/")).is_err());
    assert!(validate_workspace_path(Path::new("///")).is_err());
}

#[test]
fn test_adversarial_inter_directory_symlink_cycles() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    let dir_a = base.join("dir_a");
    let dir_b = base.join("dir_b");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();

    let link_a = dir_a.join("link_to_b");
    let link_b = dir_b.join("link_to_a");

    let _ = std::os::unix::fs::symlink("../dir_b/link_to_a", &link_a);
    let _ = std::os::unix::fs::symlink("../dir_a/link_to_b", &link_b);

    let res = validate_workspace_path(&link_a);
    assert!(
        matches!(res, Err(IsolinearError::SecurityViolation(ref msg)) if msg.contains("loop")),
        "Inter-directory symlink cycle must produce SecurityViolation loop error, got: {res:?}"
    );
}

#[test]
fn test_adversarial_multihop_nonexistent_persist_chain() {
    let temp = tempdir().expect("Failed to create tempdir");
    let base = temp.path();

    // hop3 -> /persist/nonexistent/subfile
    let hop3 = base.join("hop3");
    let _ = std::os::unix::fs::symlink("/persist/nonexistent/subfile", &hop3);

    // hop2 -> hop3
    let hop2 = base.join("hop2");
    let _ = std::os::unix::fs::symlink(&hop3, &hop2);

    // hop1 -> hop2
    let hop1 = base.join("hop1");
    let _ = std::os::unix::fs::symlink(&hop2, &hop1);

    let res = validate_workspace_path(&hop1);
    assert!(
        matches!(res, Err(IsolinearError::SecurityViolation(ref msg)) if msg.contains("persist") || msg.contains("dangling")),
        "Multi-hop chain terminating in unmounted /persist must be rejected, got: {res:?}"
    );
}

#[test]
fn test_adversarial_temp_path_and_error_classification() {
    assert!(is_temp_path(Path::new("/tmp/test")));
    assert!(is_temp_path(Path::new("/var/tmp/test")));
    assert!(is_temp_path(Path::new("/build/test")));
    assert!(!is_temp_path(Path::new("/persist")));
    assert!(!is_temp_path(Path::new("/etc")));
    assert!(!is_temp_path(Path::new("/root")));

    let temp = tempdir().expect("Failed to create tempdir");
    let forbidden_targets = [
        "/persist/var/lib/isolinear",
        "/etc/shadow",
        "/root/.ssh",
        "/sys/kernel",
        "/proc/self/cmdline",
        "/dev/shm",
        "/boot/efi",
        "/run/user",
    ];

    for target in forbidden_targets {
        let link = temp
            .path()
            .join(format!("link_to_{}", target.replace('/', "_")));
        let _ = std::os::unix::fs::symlink(target, &link);
        let res = validate_workspace_path(&link);
        assert!(
            matches!(res, Err(IsolinearError::SecurityViolation(_))),
            "Expected SecurityViolation for target '{target}', got: {res:?}"
        );
    }
}

#[test]
fn test_nix_store_and_other_user_home_rejected() {
    for forbidden in [
        "/nix",
        "/nix/store",
        "/home/another_user/git/project",
        "/home/victim/workspace/app",
    ] {
        let res = validate_workspace_path(Path::new(forbidden));
        assert!(
            matches!(res, Err(IsolinearError::SecurityViolation(_))),
            "Path '{forbidden}' must be rejected with SecurityViolation, got: {res:?}"
        );
    }
}
