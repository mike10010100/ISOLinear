//! Persistent, secret-separated LLM provider configuration (`~/.config/isolinear/llm.json`).
//!
//! Stores non-secret neural engine settings (`provider`, `endpoint`, `model`, `timeout_secs`,
//! `num_ctx`) atomically in `$XDG_CONFIG_HOME/isolinear/llm.json` so operators can switch
//! local Ollama servers, remote OpenAI-compatible endpoints, or cloud providers live from the
//! Quickshell HUD or CLI without restarting any daemon or editing systemd drop-ins.
//!
//! Optional API keys entered directly by the operator are stored separately in a `0600`
//! sibling file (`llm.secret`) and are never serialized into `llm.json` or MCP responses.

use crate::error::{IsolinearError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Supported LLM provider identifiers.
pub const VALID_LLM_PROVIDERS: &[&str] = &["ollama", "openai", "anthropic", "gemini"];

/// Non-secret persisted LLM backend configuration (`llm.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedLlmConfig {
    /// Provider protocol (`"ollama"`, `"openai"`, `"anthropic"`, `"gemini"`).
    pub provider: String,
    /// Base HTTP(S) endpoint URL (e.g. `http://127.0.0.1:11434`).
    pub endpoint: String,
    /// Model identifier (e.g. `gemma4:26b`, `qwen2.5-coder:latest`, `claude-sonnet-4-20250514`).
    pub model: String,
    /// HTTP streaming timeout in seconds (`15..=900`, default: `180`).
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Optional Ollama `num_ctx` context window override (`2048..=131072`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num_ctx: Option<u64>,
    /// Unix epoch seconds when this configuration was last updated.
    #[serde(default)]
    pub updated_at: u64,
}

const fn default_timeout_secs() -> u64 {
    180
}

/// Normalizes and validates a provider string into one of [`VALID_LLM_PROVIDERS`].
pub fn normalize_llm_provider(raw: &str) -> Result<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ollama" => Ok("ollama".to_string()),
        "openai" | "v1" | "openai_compat" => Ok("openai".to_string()),
        "anthropic" | "claude" => Ok("anthropic".to_string()),
        "gemini" | "google" => Ok("gemini".to_string()),
        other => Err(IsolinearError::InvalidConfig(format!(
            "Unsupported LLM provider '{other}': expected ollama, openai, anthropic, or gemini"
        ))),
    }
}

/// Returns the default HTTP(S) base endpoint URL for a normalized provider name.
#[must_use]
pub fn default_endpoint_for_provider(provider: &str) -> &'static str {
    match provider {
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com",
        "gemini" => "https://generativelanguage.googleapis.com",
        _ => "http://127.0.0.1:11434",
    }
}

/// Returns the default model identifier for a normalized provider name.
#[must_use]
pub fn default_model_for_provider(provider: &str) -> &'static str {
    match provider {
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-sonnet-4-20250514",
        "gemini" => "gemini-2.5-flash",
        _ => "qwen2.5-coder:latest",
    }
}

/// Validates and normalizes an HTTP(S) LLM endpoint URL.
pub fn validate_llm_endpoint(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.contains(char::is_whitespace)
        || trimmed.contains('\0')
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Invalid LLM endpoint URL '{raw}'"
        )));
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .ok_or_else(|| {
            IsolinearError::InvalidConfig(format!(
                "LLM endpoint '{raw}' must start with http:// or https://"
            ))
        })?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err(IsolinearError::InvalidConfig(format!(
            "LLM endpoint '{raw}' is missing a host"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates a model name string.
pub fn validate_llm_model(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed.contains('\0')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Invalid LLM model identifier '{raw}': must be 1..=160 printable characters"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates and normalizes a [`PersistedLlmConfig`].
pub fn validate_persisted_llm_config(cfg: &PersistedLlmConfig) -> Result<PersistedLlmConfig> {
    let provider = normalize_llm_provider(&cfg.provider)?;
    let endpoint = if cfg.endpoint.trim().is_empty() {
        default_endpoint_for_provider(&provider).to_string()
    } else {
        validate_llm_endpoint(&cfg.endpoint)?
    };
    let model = if cfg.model.trim().is_empty() {
        default_model_for_provider(&provider).to_string()
    } else {
        validate_llm_model(&cfg.model)?
    };
    let timeout_secs = if cfg.timeout_secs == 0 {
        default_timeout_secs()
    } else {
        cfg.timeout_secs.clamp(15, 900)
    };
    let num_ctx = cfg.num_ctx.map(|n| n.clamp(2048, 131_072));
    Ok(PersistedLlmConfig {
        provider,
        endpoint,
        model,
        timeout_secs,
        num_ctx,
        updated_at: cfg.updated_at,
    })
}

/// Resolves the default `llm.json` configuration path from `$ISOLINEAR_LLM_CONFIG` or
/// `$XDG_CONFIG_HOME/isolinear/llm.json`.
#[must_use]
pub fn default_llm_config_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("ISOLINEAR_LLM_CONFIG") {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    default_xdg_config_dir().join("isolinear/llm.json")
}

/// Resolves the sibling `0600` secret file path (`llm.secret`) alongside `config_path`.
#[must_use]
pub fn secret_path_for_config(config_path: &Path) -> PathBuf {
    config_path.with_file_name("llm.secret")
}

/// Loads [`PersistedLlmConfig`] from `config_path` if present and valid.
#[must_use]
pub fn load_llm_config_from(config_path: &Path) -> Option<PersistedLlmConfig> {
    let text = std::fs::read_to_string(config_path).ok()?;
    let parsed: PersistedLlmConfig = serde_json::from_str(&text).ok()?;
    validate_persisted_llm_config(&parsed).ok()
}

/// Loads [`PersistedLlmConfig`] from the default path if present and valid.
#[must_use]
pub fn load_default_llm_config() -> Option<PersistedLlmConfig> {
    load_llm_config_from(&default_llm_config_path())
}

/// Atomically validates and saves [`PersistedLlmConfig`] to `config_path`.
pub fn save_llm_config_to(
    config_path: &Path,
    cfg: &PersistedLlmConfig,
) -> Result<PersistedLlmConfig> {
    let valid = validate_persisted_llm_config(cfg)?;
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(&valid)
        .map_err(|e| IsolinearError::InvalidConfig(format!("Failed serializing llm.json: {e}")))?;
    let tmp = config_path.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, config_path)?;
    Ok(valid)
}

/// Removes `llm.json` (and optionally leaves `llm.secret` intact) to revert to environment defaults.
pub fn reset_llm_config_at(config_path: &Path) -> Result<bool> {
    if !config_path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(config_path)?;
    Ok(true)
}

/// Loads an optional provider API key from the `0600` sibling `llm.secret` file.
#[must_use]
pub fn load_provider_api_key(config_path: &Path, provider: &str) -> Option<String> {
    let secret_path = secret_path_for_config(config_path);
    let text = std::fs::read_to_string(secret_path).ok()?;
    let map: BTreeMap<String, String> = serde_json::from_str(&text).ok()?;
    let normalized = normalize_llm_provider(provider).ok()?;
    map.get(&normalized)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Stores or clears a provider API key in the `0600` sibling `llm.secret` file.
pub fn save_provider_api_key(
    config_path: &Path,
    provider: &str,
    api_key: Option<&str>,
) -> Result<()> {
    let normalized = normalize_llm_provider(provider)?;
    let secret_path = secret_path_for_config(config_path);
    if let Some(parent) = secret_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut map: BTreeMap<String, String> = std::fs::read_to_string(&secret_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();

    match api_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(key) => {
            if key.contains('\0') || key.contains('\n') || key.len() > 1024 {
                return Err(IsolinearError::InvalidConfig(
                    "Invalid API key format".to_string(),
                ));
            }
            map.insert(normalized, key.to_string());
        }
        None => {
            map.remove(&normalized);
        }
    }

    let body = serde_json::to_string_pretty(&map).map_err(|e| {
        IsolinearError::InvalidConfig(format!("Failed serializing llm.secret: {e}"))
    })?;
    let tmp = secret_path.with_extension("secret.tmp");
    std::fs::write(&tmp, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &secret_path)?;
    Ok(())
}

fn default_xdg_config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".config");
        }
    }
    PathBuf::from("/tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_llm_config_validation_and_persistence_roundtrip(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let cfg_path = tmp.path().join("llm.json");

        assert_eq!(normalize_llm_provider("Ollama")?, "ollama");
        assert_eq!(normalize_llm_provider("claude")?, "anthropic");
        assert_eq!(normalize_llm_provider("google")?, "gemini");
        assert!(normalize_llm_provider("invalid_backend").is_err());

        assert!(validate_llm_endpoint("ftp://bad.host").is_err());
        assert!(validate_llm_endpoint("http://bad host:11434").is_err());
        assert_eq!(
            validate_llm_endpoint("http://192.168.1.50:11434/")?,
            "http://192.168.1.50:11434"
        );

        let saved = save_llm_config_to(
            &cfg_path,
            &PersistedLlmConfig {
                provider: "ollama".to_string(),
                endpoint: "http://192.168.1.50:11434/".to_string(),
                model: "gemma4:26b".to_string(),
                timeout_secs: 5, // clamped to 15
                num_ctx: Some(16_384),
                updated_at: 1_700_000_000,
            },
        )?;
        assert_eq!(saved.timeout_secs, 15);
        assert_eq!(saved.endpoint, "http://192.168.1.50:11434");

        let loaded = load_llm_config_from(&cfg_path);
        assert_eq!(loaded, Some(saved));

        // API keys live strictly in 0600 llm.secret, never in llm.json
        save_provider_api_key(&cfg_path, "anthropic", Some("sk-test-12345"))?;
        let raw_json = std::fs::read_to_string(&cfg_path)?;
        assert!(!raw_json.contains("sk-test-12345"));
        assert_eq!(
            load_provider_api_key(&cfg_path, "anthropic").as_deref(),
            Some("sk-test-12345")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(secret_path_for_config(&cfg_path))?
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        assert!(reset_llm_config_at(&cfg_path)?);
        assert!(!reset_llm_config_at(&cfg_path)?);
        assert_eq!(load_llm_config_from(&cfg_path), None);
        Ok(())
    }
}
