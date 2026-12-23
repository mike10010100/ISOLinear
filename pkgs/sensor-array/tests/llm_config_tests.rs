//! Integration tests for v1.8.0 Persistent LLM Config & Live Model Switcher MCP Tools.

use sensor_array::timeline::TimelineStore;
use sensor_array::tools::{is_audit_worthy_tool, ToolRegistry};
use serde_json::{json, Value};
use std::sync::Arc;

static LLM_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn test_v180_llm_config_tools_registered_and_lifecycle(
) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = LLM_ENV_LOCK.lock().await;
    assert!(!is_audit_worthy_tool("llm_get_config"));
    assert!(!is_audit_worthy_tool("llm_list_models"));
    assert!(is_audit_worthy_tool("llm_set_config"));

    let Ok(registry) = ToolRegistry::new().await else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let cfg_file = tmp.path().join("llm.json");
    std::env::set_var("ISOLINEAR_LLM_CONFIG", &cfg_file);

    let timeline = Arc::new(TimelineStore::open_in_memory()?);
    let registry = registry.with_timeline(timeline);
    let tools = registry.list_tools();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        tools.len() >= 62,
        "Expected at least 62 built-in MCP tools, got {}",
        tools.len()
    );
    for expected in ["llm_get_config", "llm_set_config", "llm_list_models"] {
        assert!(names.contains(&expected), "Missing LLM tool: {expected}");
    }

    // Save a custom Ollama config and confirm get_config reflects it with zero secret leakage
    isolinear_core::save_provider_api_key(&cfg_file, "openai", Some("sk-secret-do-not-leak"))?;
    let set_res = registry
        .call_tool(
            "llm_set_config",
            json!({
                "provider": "ollama",
                "endpoint": "http://127.0.0.1:11434",
                "model": "gemma4:26b",
                "num_ctx": 24576
            }),
        )
        .await?;
    assert!(!set_res.is_error);
    let set_val: Value = serde_json::from_str(&set_res.content[0].text)?;
    assert_eq!(set_val["saved"], true);
    assert_eq!(set_val["config"]["model"], "gemma4:26b");
    assert_eq!(set_val["config"]["num_ctx"], 24_576);

    let get_res = registry.call_tool("llm_get_config", json!({})).await?;
    assert!(!get_res.is_error);
    assert!(!get_res.content[0].text.contains("sk-secret-do-not-leak"));
    let get_val: Value = serde_json::from_str(&get_res.content[0].text)?;
    assert_eq!(get_val["provider"], "ollama");
    assert_eq!(get_val["model"], "gemma4:26b");
    assert_eq!(get_val["source"], "config_file");

    // Reject invalid scheme
    let bad_url = registry
        .call_tool(
            "llm_set_config",
            json!({ "provider": "ollama", "endpoint": "file:///etc/passwd" }),
        )
        .await;
    assert!(bad_url.is_err());

    // Reset reverts to environment
    let reset_res = registry
        .call_tool("llm_set_config", json!({ "reset": true }))
        .await?;
    assert!(!reset_res.is_error);
    let reset_val: Value = serde_json::from_str(&reset_res.content[0].text)?;
    assert_eq!(reset_val["reset"], true);
    assert_eq!(reset_val["source"], "environment");

    Ok(())
}
