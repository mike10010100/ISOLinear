//! Integration tests for Phase 3 Smart Intent Opener & Stateful Holodeck Sessions in `sensor-array`.

use sensor_array::{is_audit_worthy_tool, TimelineStore, ToolRegistry};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::test]
async fn test_phase3_tools_registered_and_intent_open_file_via_registry(
) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let registry = registry.with_timeline(Arc::new(TimelineStore::open_in_memory()?));

    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    for expected in [
        "holodeck_session_create",
        "holodeck_session_exec",
        "holodeck_session_diff",
        "holodeck_session_destroy",
        "intent_open_file",
    ] {
        assert!(
            names.contains(&expected),
            "Expected Phase 3 MCP tool '{expected}' to be registered; found: {names:?}"
        );
    }

    assert!(!is_audit_worthy_tool("holodeck_session_diff"));
    assert!(is_audit_worthy_tool("holodeck_session_create"));
    assert!(is_audit_worthy_tool("holodeck_session_exec"));
    assert!(is_audit_worthy_tool("holodeck_session_destroy"));
    assert!(is_audit_worthy_tool("intent_open_file"));

    let tmp = tempfile::tempdir()?;
    let pcap = tmp.path().join("subspace.pcap");
    std::fs::write(&pcap, [0xD4, 0xC3, 0xB2, 0xA1, 0x02, 0x00, 0x04, 0x00])?;

    let open_res = registry
        .call_tool(
            "intent_open_file",
            json!({ "path": pcap.to_string_lossy(), "execute": false }),
        )
        .await?;
    assert!(!open_res.is_error);
    let parsed: serde_json::Value = serde_json::from_str(&open_res.content[0].text)?;
    assert_eq!(
        parsed["plan"]["file_type"]["mime_type"],
        "application/vnd.tcpdump.pcap"
    );
    assert_eq!(parsed["plan"]["nixpkgs_package"], "wireshark");
    assert_eq!(parsed["plan"]["untrusted_download"], true);

    // Protected paths must fail closed
    assert!(registry
        .call_tool("intent_open_file", json!({ "path": "/etc/passwd" }))
        .await
        .is_err());

    Ok(())
}

#[tokio::test]
async fn test_phase3_stateful_worktree_sessions_via_registry(
) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let registry = registry.with_timeline(Arc::new(TimelineStore::open_in_memory()?));

    let tmp = tempfile::tempdir()?;
    let repo = tmp.path().join("session_repo");
    std::fs::create_dir_all(&repo)?;
    for args in [
        vec!["init"],
        vec!["config", "user.email", "iso@isolinear.local"],
        vec!["config", "user.name", "ISO"],
    ] {
        let st = tokio::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .status()
            .await?;
        assert!(st.success());
    }
    std::fs::write(repo.join("app.txt"), "v1\n")?;
    assert!(tokio::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["add", "."])
        .status()
        .await?
        .success());
    assert!(tokio::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["commit", "-m", "initial"])
        .status()
        .await?
        .success());

    // 1. Create stateful worktree session
    let create_res = registry
        .call_tool(
            "holodeck_session_create",
            json!({ "repo_path": repo.to_string_lossy() }),
        )
        .await?;
    assert!(!create_res.is_error);
    let info: serde_json::Value = serde_json::from_str(&create_res.content[0].text)?;
    let session_id = info["session_id"].as_str().unwrap_or("").to_string();
    let wt_path = PathBuf::from(info["worktree_path"].as_str().unwrap_or(""));
    assert!(!session_id.is_empty());
    assert!(wt_path.is_dir());

    // 2. Mutate file inside session worktree and inspect live diff
    std::fs::write(wt_path.join("app.txt"), "v1\nv2-in-session\n")?;
    let diff_res = registry
        .call_tool("holodeck_session_diff", json!({ "session_id": session_id }))
        .await?;
    assert!(!diff_res.is_error);
    let diff_json: serde_json::Value = serde_json::from_str(&diff_res.content[0].text)?;
    assert_eq!(diff_json["has_changes"], true);
    assert!(diff_json["diff"]
        .as_str()
        .is_some_and(|d| d.contains("+v2-in-session")));

    // 3. Destroy session and confirm final diff + pristine host repo
    let destroy_res = registry
        .call_tool(
            "holodeck_session_destroy",
            json!({ "session_id": session_id }),
        )
        .await?;
    assert!(!destroy_res.is_error);
    let destroy_json: serde_json::Value = serde_json::from_str(&destroy_res.content[0].text)?;
    assert!(destroy_json["final_diff"]
        .as_str()
        .is_some_and(|d| d.contains("+v2-in-session")));
    assert_eq!(std::fs::read_to_string(repo.join("app.txt"))?, "v1\n");

    Ok(())
}
