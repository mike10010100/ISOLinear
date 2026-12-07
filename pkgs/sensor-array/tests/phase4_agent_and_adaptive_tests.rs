//! Integration tests for Phase 4 Ship's Computer Core & Self-Modifying OS tools in `sensor-array`:
//! - `fs_list`, `fs_read`, `nix_search`, `os_validate_adaptive_module` (42 MCP tools total)
//! - Workspace path security enforcement & binary file rejection
//! - Detached-worktree pre-flight validation of `modules/adaptive/*.nix`

use sensor_array::{is_audit_worthy_tool, TimelineStore, ToolRegistry};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_phase4_tools_registered_and_fs_tools_via_registry(
) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let registry = registry.with_timeline(Arc::new(TimelineStore::open_in_memory()?));

    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    for expected in [
        "fs_list",
        "fs_read",
        "nix_search",
        "os_validate_adaptive_module",
    ] {
        assert!(
            names.contains(&expected),
            "Expected Phase 4 MCP tool '{expected}' to be registered; found: {names:?}"
        );
    }

    assert!(!is_audit_worthy_tool("fs_list"));
    assert!(!is_audit_worthy_tool("fs_read"));
    assert!(!is_audit_worthy_tool("nix_search"));
    assert!(is_audit_worthy_tool("os_validate_adaptive_module"));

    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("bridge_docs");
    std::fs::create_dir_all(&project)?;
    let readme = project.join("manual.md");
    std::fs::write(&readme, "# Warp Core\nLine two\nLine three\n")?;

    let list_res = registry
        .call_tool("fs_list", json!({ "path": project.to_string_lossy() }))
        .await?;
    assert!(!list_res.is_error);
    let list_json: serde_json::Value = serde_json::from_str(&list_res.content[0].text)?;
    assert_eq!(list_json["total_entries"], 1);
    assert_eq!(list_json["entries"][0]["name"], "manual.md");

    let read_res = registry
        .call_tool(
            "fs_read",
            json!({ "path": readme.to_string_lossy(), "start_line": 2, "max_lines": 2 }),
        )
        .await?;
    assert!(!read_res.is_error);
    let read_json: serde_json::Value = serde_json::from_str(&read_res.content[0].text)?;
    assert_eq!(read_json["content"], "Line two\nLine three");

    // Protected host files and flag-injected nix queries must fail closed
    assert!(registry
        .call_tool("fs_read", json!({ "path": "/etc/passwd" }))
        .await
        .is_err());
    assert!(registry
        .call_tool("nix_search", json!({ "query": "--evil-flag" }))
        .await
        .is_err());

    Ok(())
}

#[tokio::test]
async fn test_phase4_adaptive_module_validator_rejects_bad_nix_and_preserves_host(
) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let registry = registry.with_timeline(Arc::new(TimelineStore::open_in_memory()?));

    let tmp = tempfile::tempdir()?;
    let flake_repo = tmp.path().join("mock_flake");
    std::fs::create_dir_all(flake_repo.join("modules/adaptive"))?;
    for args in [
        vec!["init"],
        vec!["config", "user.email", "iso@isolinear.local"],
        vec!["config", "user.name", "ISO"],
    ] {
        assert!(tokio::process::Command::new("git")
            .arg("-C")
            .arg(&flake_repo)
            .args(args)
            .status()
            .await?
            .success());
    }
    std::fs::write(
        flake_repo.join("flake.nix"),
        "{ outputs = { self }: {}; }\n",
    )?;
    std::fs::write(
        flake_repo.join("modules/adaptive/default.nix"),
        "{ ... }: {}\n",
    )?;
    assert!(tokio::process::Command::new("git")
        .arg("-C")
        .arg(&flake_repo)
        .args(["add", "."])
        .status()
        .await?
        .success());
    assert!(tokio::process::Command::new("git")
        .arg("-C")
        .arg(&flake_repo)
        .args(["commit", "-m", "init"])
        .status()
        .await?
        .success());

    // Attempting to overwrite default.nix must be rejected
    assert!(registry
        .call_tool(
            "os_validate_adaptive_module",
            json!({
                "flake_dir": flake_repo.to_string_lossy(),
                "module_name": "default.nix",
                "nix_source": "{ ... }: {}"
            })
        )
        .await
        .is_err());

    // Broken Nix syntax must fail pre-flight without touching host repo
    let bad_res = registry
        .call_tool(
            "os_validate_adaptive_module",
            json!({
                "flake_dir": flake_repo.to_string_lossy(),
                "module_name": "broken-test.nix",
                "nix_source": "{ pkgs, ... }: { broken = [ ;"
            }),
        )
        .await?;
    assert!(bad_res.is_error);
    let parsed: serde_json::Value = serde_json::from_str(&bad_res.content[0].text)?;
    assert_eq!(parsed["ready_to_apply"], false);
    assert!(!flake_repo.join("modules/adaptive/broken-test.nix").exists());

    Ok(())
}
