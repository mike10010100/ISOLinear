//! LLM inference client and autonomous tool-calling engine for `agent-bridge`.

use crate::error::{AgentError, Result};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

/// Provider protocol flavor for LLM inference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LlmProvider {
    /// Native Ollama HTTP API (`/api/chat` with NDJSON streaming).
    #[default]
    Ollama,
    /// OpenAI-compatible chat completions API (`/v1/chat/completions` with SSE streaming).
    OpenAi,
    /// Native Anthropic Messages API (`/v1/messages` with SSE streaming).
    Anthropic,
    /// Native Google Gemini API (`/v1beta/models/{model}:streamGenerateContent?alt=sse`).
    Gemini,
}

impl LlmProvider {
    /// Canonical lowercase provider identifier matching `llm.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
        }
    }

    /// Parses a provider string (`ollama`, `openai`, `anthropic`, `gemini`) into an [`LlmProvider`].
    #[must_use]
    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ollama" => Some(Self::Ollama),
            "openai" | "v1" | "openai_compat" => Some(Self::OpenAi),
            "anthropic" | "claude" => Some(Self::Anthropic),
            "gemini" | "google" => Some(Self::Gemini),
            _ => None,
        }
    }
}

/// Configuration options for the LLM client backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmConfig {
    /// Base URL for the LLM endpoint (e.g. `http://127.0.0.1:11434`).
    pub endpoint: String,
    /// Model name (e.g. `qwen2.5-coder:latest`, `llama3.2`).
    pub model: String,
    /// Optional bearer authentication token for remote endpoints.
    pub api_key: Option<String>,
    /// Provider protocol flavor (Ollama or OpenAI-compatible).
    pub provider: LlmProvider,
    /// Request timeout in seconds.
    pub timeout_secs: u64,
}

impl LlmConfig {
    /// Resolves the active LLM configuration along with its source (`"config_file"` or `"environment"`).
    ///
    /// When `~/.config/isolinear/llm.json` exists (and `ISOLINEAR_LLM_OVERRIDE_ENV=1` is not set),
    /// the operator's persisted selection takes precedence over static NixOS session defaults so
    /// switching models from the HUD or CLI applies immediately without restarting Quickshell.
    #[must_use]
    pub fn resolve_with_source() -> (Self, &'static str) {
        let force_env = std::env::var("ISOLINEAR_LLM_OVERRIDE_ENV")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let config_path = isolinear_core::default_llm_config_path();

        if !force_env {
            if let Some(persisted) = isolinear_core::load_llm_config_from(&config_path) {
                let provider =
                    LlmProvider::from_str_opt(&persisted.provider).unwrap_or(LlmProvider::Ollama);
                let api_key =
                    isolinear_core::load_provider_api_key(&config_path, provider.as_str())
                        .or_else(|| resolve_api_key_from_env(provider));
                return (
                    Self {
                        endpoint: persisted.endpoint,
                        model: persisted.model,
                        api_key,
                        provider,
                        timeout_secs: persisted.timeout_secs.clamp(15, 900),
                    },
                    "config_file",
                );
            }
        }

        let cfg = Self::from_env_only(&config_path);
        (cfg, "environment")
    }

    fn from_env_only(config_path: &std::path::Path) -> Self {
        let explicit_url = std::env::var("ISOLINEAR_LLM_URL")
            .or_else(|_| std::env::var("OLLAMA_HOST"))
            .ok()
            .filter(|s| !s.trim().is_empty());

        let explicit_provider = std::env::var("ISOLINEAR_LLM_PROVIDER")
            .unwrap_or_default()
            .to_lowercase();

        let provider = LlmProvider::from_str_opt(&explicit_provider).unwrap_or_else(|| {
            explicit_url.as_ref().map_or_else(
                || {
                    if std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
                        LlmProvider::Anthropic
                    } else if std::env::var("GEMINI_API_KEY")
                        .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                        .is_ok_and(|k| !k.trim().is_empty())
                    {
                        LlmProvider::Gemini
                    } else if std::env::var("OPENAI_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
                        LlmProvider::OpenAi
                    } else {
                        LlmProvider::Ollama
                    }
                },
                |url| {
                    if url.contains("anthropic.com") {
                        LlmProvider::Anthropic
                    } else if url.contains("generativelanguage.googleapis.com") {
                        LlmProvider::Gemini
                    } else if url.contains("/v1") {
                        LlmProvider::OpenAi
                    } else {
                        LlmProvider::Ollama
                    }
                },
            )
        });

        let endpoint = explicit_url.unwrap_or_else(|| {
            isolinear_core::default_endpoint_for_provider(provider.as_str()).to_string()
        });

        let model = std::env::var("ISOLINEAR_LLM_MODEL")
            .or_else(|_| std::env::var("OLLAMA_MODEL"))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                isolinear_core::default_model_for_provider(provider.as_str()).to_string()
            });

        let api_key = resolve_api_key_from_env(provider)
            .or_else(|| isolinear_core::load_provider_api_key(config_path, provider.as_str()));

        let timeout_secs = std::env::var("ISOLINEAR_LLM_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(180, |v| v.clamp(15, 900));

        Self {
            endpoint,
            model,
            api_key,
            provider,
            timeout_secs,
        }
    }
}

fn parse_provider_model_names(provider: LlmProvider, val: &Value) -> Vec<String> {
    let mut models: Vec<String> = match provider {
        LlmProvider::Ollama => val
            .get("models")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("name").and_then(Value::as_str))
                    .map(String::from)
                    .collect()
            }),
        LlmProvider::OpenAi => val
            .get("data")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(Value::as_str))
                    .map(String::from)
                    .collect()
            }),
        LlmProvider::Gemini => val
            .get("models")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let name = m.get("name").and_then(Value::as_str)?;
                        Some(name.strip_prefix("models/").unwrap_or(name).to_string())
                    })
                    .collect()
            }),
        LlmProvider::Anthropic => Vec::new(),
    };
    models.sort();
    models.dedup();
    models
}

fn resolve_api_key_from_env(provider: LlmProvider) -> Option<String> {
    std::env::var("ISOLINEAR_LLM_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| match provider {
            LlmProvider::Anthropic => std::env::var("ANTHROPIC_API_KEY").ok(),
            LlmProvider::Gemini => std::env::var("GEMINI_API_KEY")
                .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                .ok(),
            LlmProvider::OpenAi | LlmProvider::Ollama => std::env::var("OPENAI_API_KEY").ok(),
        })
        .filter(|k| !k.trim().is_empty())
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self::resolve_with_source().0
    }
}

/// A structured chat message in an inference conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Role of the speaker ("system", "user", "assistant", or "tool").
    pub role: String,
    /// Text content of the message.
    pub content: String,
    /// Optional tool calls initiated by the assistant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<LlmToolCall>>,
    /// Optional tool call identifier pairing a `role: "tool"` result to an assistant tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Optional base64-encoded PNG images attached for multimodal vision models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<String>>,
}

impl ChatMessage {
    /// Creates a system instruction message.
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            images: None,
        }
    }

    /// Creates a user input message.
    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            images: None,
        }
    }

    /// Creates a multimodal user message with attached base64 PNG images.
    #[must_use]
    pub fn user_with_images(content: impl Into<String>, images: Vec<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            images: (!images.is_empty()).then_some(images),
        }
    }

    /// Creates an assistant response message.
    #[must_use]
    pub fn assistant(content: impl Into<String>, tool_calls: Option<Vec<LlmToolCall>>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            tool_calls,
            tool_call_id: None,
            images: None,
        }
    }

    /// Creates a tool response message with execution output.
    #[must_use]
    pub fn tool(content: impl Into<String>) -> Self {
        Self::tool_with_id(None, content)
    }

    /// Creates a tool response message paired with an explicit `tool_call_id`.
    #[must_use]
    pub fn tool_with_id(tool_call_id: Option<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            tool_calls: None,
            tool_call_id,
            images: None,
        }
    }

    /// Creates a multimodal tool response carrying base64 PNG screen captures.
    #[must_use]
    pub fn tool_with_images(
        tool_call_id: Option<String>,
        content: impl Into<String>,
        images: Vec<String>,
    ) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            tool_calls: None,
            tool_call_id,
            images: (!images.is_empty()).then_some(images),
        }
    }
}

/// An individual tool call requested by the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmToolCall {
    /// Optional provider-assigned call ID (required by `OpenAI` tool-result correlation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Target tool name.
    pub name: String,
    /// Arguments provided as structured JSON.
    pub arguments: Value,
}

#[derive(Debug, Default)]
struct PendingOpenAiToolCall {
    id: Option<String>,
    name: String,
    arguments_raw: String,
}

/// The result of an LLM turn stream.
#[derive(Debug, Clone)]
pub enum LlmTurnOutcome {
    /// Generation completed with final text and no further tool calls.
    Finished {
        /// The complete synthesized text from this round.
        full_text: String,
    },
    /// The model requested execution of one or more tools.
    ToolCalls {
        /// Any accompanying text thought or explanation.
        text: String,
        /// The list of requested tool invocations.
        calls: Vec<LlmToolCall>,
    },
}

/// HTTP client for streaming LLM inference.
#[derive(Debug, Clone)]
pub struct LlmClient {
    config: LlmConfig,
    http: reqwest::Client,
}

impl LlmClient {
    /// Creates a new `LlmClient` with the given configuration.
    #[must_use]
    pub fn new(config: LlmConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs))
            .build()
            .unwrap_or_default();
        Self { config, http }
    }

    /// Returns a reference to the active configuration.
    #[must_use]
    pub const fn config(&self) -> &LlmConfig {
        &self.config
    }

    /// Probes the endpoint to check if the LLM backend service is online and responding.
    pub async fn is_available(&self) -> bool {
        if matches!(
            self.config.provider,
            LlmProvider::Anthropic | LlmProvider::Gemini
        ) {
            return self
                .config
                .api_key
                .as_ref()
                .is_some_and(|k| !k.trim().is_empty());
        }

        let probe_url = match self.config.provider {
            LlmProvider::Ollama => {
                let base = self.config.endpoint.trim_end_matches('/');
                format!("{base}/api/tags")
            }
            LlmProvider::OpenAi => {
                let base = self.config.endpoint.trim_end_matches('/');
                if base.ends_with("/v1") {
                    format!("{base}/models")
                } else {
                    format!("{base}/v1/models")
                }
            }
            LlmProvider::Anthropic | LlmProvider::Gemini => unreachable!(),
        };

        let mut req = self
            .http
            .get(&probe_url)
            .timeout(Duration::from_millis(1500));

        if let Some(ref key) = self.config.api_key {
            req = req.header(AUTHORIZATION, format!("Bearer {key}"));
        }

        req.send()
            .await
            .is_ok_and(|resp| resp.status().is_success())
    }

    /// Discovers available models from the configured LLM endpoint.
    pub async fn list_models(&self) -> Result<Vec<String>> {
        let base = self.config.endpoint.trim_end_matches('/');
        if self.config.provider == LlmProvider::Anthropic {
            return if self
                .config
                .api_key
                .as_ref()
                .is_some_and(|k| !k.trim().is_empty())
            {
                Ok(vec![
                    "claude-sonnet-4-20250514".to_string(),
                    "claude-opus-4-20250514".to_string(),
                    "claude-haiku-4-5-20251001".to_string(),
                ])
            } else {
                Err(AgentError::Llm(
                    "Anthropic API key not configured".to_string(),
                ))
            };
        }

        let url = match self.config.provider {
            LlmProvider::Ollama => format!("{base}/api/tags"),
            LlmProvider::OpenAi if base.ends_with("/v1") => format!("{base}/models"),
            LlmProvider::OpenAi => format!("{base}/v1/models"),
            LlmProvider::Gemini => {
                let Some(ref key) = self.config.api_key else {
                    return Err(AgentError::Llm("Gemini API key not configured".to_string()));
                };
                format!("{base}/v1beta/models?key={key}")
            }
            LlmProvider::Anthropic => unreachable!(),
        };

        let mut req = self.http.get(&url).timeout(Duration::from_secs(4));
        if self.config.provider == LlmProvider::OpenAi {
            if let Some(ref key) = self.config.api_key {
                req = req.header(AUTHORIZATION, format!("Bearer {key}"));
            }
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            return Err(AgentError::Llm(format!(
                "{} model probe returned HTTP {}",
                self.config.provider.as_str(),
                resp.status()
            )));
        }
        let val: Value = resp.json().await?;
        Ok(parse_provider_model_names(self.config.provider, &val))
    }

    /// Executes a streaming conversation turn, notifying `on_token` for text fragments.
    pub async fn stream_turn<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[Value],
        mut on_token: F,
    ) -> Result<LlmTurnOutcome>
    where
        F: FnMut(&str),
    {
        match self.config.provider {
            LlmProvider::Ollama => self.stream_ollama(messages, tools, &mut on_token).await,
            LlmProvider::OpenAi => self.stream_openai(messages, tools, &mut on_token).await,
            LlmProvider::Anthropic => self.stream_anthropic(messages, tools, &mut on_token).await,
            LlmProvider::Gemini => self.stream_gemini(messages, tools, &mut on_token).await,
        }
    }

    /// Resolves the Ollama context window (`options.num_ctx`).
    ///
    /// `ISOLinear` exposes 40+ MCP tool schemas (~6k tokens total). Ollama's built-in
    /// default of 4096 silently truncates the system prompt and the first ~40 tools
    /// (and busts the KV prompt cache on turn 2), so we default to `16384`.
    #[must_use]
    pub fn resolve_ollama_num_ctx() -> u32 {
        if let Some(cfg_ctx) = isolinear_core::load_default_llm_config().and_then(|c| c.num_ctx) {
            let clamped = cfg_ctx.clamp(4_096, 131_072);
            return u32::try_from(clamped).unwrap_or(16_384);
        }
        std::env::var("ISOLINEAR_OLLAMA_NUM_CTX")
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .map_or(16_384, |v| v.clamp(4_096, 131_072))
    }

    /// Formats conversation messages into native Ollama `/api/chat` JSON schema,
    /// wrapping assistant `tool_calls` inside `{"type": "function", "function": {"name", "arguments"}}`.
    #[must_use]
    pub fn format_ollama_messages(messages: &[ChatMessage]) -> Vec<Value> {
        messages
            .iter()
            .map(|m| {
                let mut obj = json!({
                    "role": m.role,
                    "content": m.content,
                });
                if m.role == "assistant" {
                    if let Some(ref calls) = m.tool_calls {
                        let formatted_calls: Vec<Value> = calls
                            .iter()
                            .map(|tc| {
                                json!({
                                    "type": "function",
                                    "function": {
                                        "name": tc.name,
                                        "arguments": tc.arguments,
                                    }
                                })
                            })
                            .collect();
                        obj["tool_calls"] = Value::Array(formatted_calls);
                    }
                }
                if let Some(ref imgs) = m.images {
                    if !imgs.is_empty() {
                        obj["images"] = json!(imgs);
                    }
                }
                obj
            })
            .collect()
    }

    /// Builds the full Ollama `/api/chat` JSON payload with explicit `options.num_ctx`
    /// and properly formatted multi-turn tool-call history.
    #[must_use]
    pub fn format_ollama_payload(
        model: &str,
        messages: &[ChatMessage],
        tools: &[Value],
        num_ctx: u32,
    ) -> Value {
        let mut body = json!({
            "model": model,
            "messages": Self::format_ollama_messages(messages),
            "stream": true,
            "options": {
                "num_ctx": num_ctx,
            },
        });

        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
        }

        body
    }

    async fn stream_ollama<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[Value],
        on_token: &mut F,
    ) -> Result<LlmTurnOutcome>
    where
        F: FnMut(&str),
    {
        let base = self.config.endpoint.trim_end_matches('/');
        let url = format!("{base}/api/chat");

        let num_ctx = Self::resolve_ollama_num_ctx();
        let body = Self::format_ollama_payload(&self.config.model, messages, tools, num_ctx);

        let mut req = self
            .http
            .post(&url)
            .header(CONTENT_TYPE, "application/json");

        if let Some(ref key) = self.config.api_key {
            req = req.header(AUTHORIZATION, format!("Bearer {key}"));
        }

        let mut res = req.json(&body).send().await?;
        if !res.status().is_success() {
            let status = res.status();
            let err_text = res.text().await.unwrap_or_default();
            return Err(AgentError::Llm(format!("Ollama HTTP {status}: {err_text}")));
        }

        let mut full_text = String::new();
        let mut tool_calls = Vec::new();
        let mut byte_buffer = Vec::new();

        while let Some(chunk) = res.chunk().await? {
            byte_buffer.extend_from_slice(&chunk);
            while let Some(pos) = byte_buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = byte_buffer.drain(..=pos).collect();
                if let Ok(line_str) = std::str::from_utf8(&line_bytes) {
                    let trimmed = line_str.trim();
                    if !trimmed.is_empty() {
                        Self::process_ollama_chunk(
                            trimmed,
                            &mut full_text,
                            &mut tool_calls,
                            on_token,
                        );
                    }
                }
            }
        }

        if !byte_buffer.is_empty() {
            if let Ok(line_str) = std::str::from_utf8(&byte_buffer) {
                let trimmed = line_str.trim();
                if !trimmed.is_empty() {
                    Self::process_ollama_chunk(trimmed, &mut full_text, &mut tool_calls, on_token);
                }
            }
        }

        if tool_calls.is_empty() {
            Ok(LlmTurnOutcome::Finished { full_text })
        } else {
            Ok(LlmTurnOutcome::ToolCalls {
                text: full_text,
                calls: tool_calls,
            })
        }
    }

    fn process_ollama_chunk<F>(
        line: &str,
        full_text: &mut String,
        tool_calls: &mut Vec<LlmToolCall>,
        on_token: &mut F,
    ) where
        F: FnMut(&str),
    {
        if let Ok(val) = serde_json::from_str::<Value>(line) {
            if let Some(msg) = val.get("message") {
                if let Some(content) = msg.get("content").and_then(Value::as_str) {
                    if !content.is_empty() {
                        full_text.push_str(content);
                        on_token(content);
                    }
                }
                if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        if let Some(func) = call.get("function") {
                            let name = func
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let arguments =
                                func.get("arguments").cloned().unwrap_or_else(|| json!({}));
                            if !name.is_empty() {
                                tool_calls.push(LlmToolCall {
                                    id,
                                    name,
                                    arguments,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    /// Formats conversation messages into strict `OpenAI` Chat Completions JSON schema,
    /// wrapping assistant `tool_calls` with `type: "function"` + stringified arguments,
    /// attaching `tool_call_id` to `role: "tool"` messages, and emitting multimodal `image_url`
    /// content arrays for vision frames.
    #[must_use]
    pub fn format_openai_messages(messages: &[ChatMessage]) -> Vec<Value> {
        let mut out = Vec::with_capacity(messages.len());
        for m in messages {
            let mut obj = json!({
                "role": m.role,
                "content": m.content,
            });
            if m.role == "assistant" {
                if let Some(ref calls) = m.tool_calls {
                    let formatted_calls: Vec<Value> = calls
                        .iter()
                        .enumerate()
                        .map(|(idx, tc)| {
                            let call_id = tc.id.clone().unwrap_or_else(|| format!("call_{idx}"));
                            let args_str = serde_json::to_string(&tc.arguments)
                                .unwrap_or_else(|_| "{}".to_string());
                            json!({
                                "id": call_id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": args_str,
                                }
                            })
                        })
                        .collect();
                    obj["tool_calls"] = Value::Array(formatted_calls);
                }
            }
            if m.role == "tool" {
                let call_id = m
                    .tool_call_id
                    .clone()
                    .unwrap_or_else(|| "call_0".to_string());
                obj["tool_call_id"] = Value::String(call_id);
                out.push(obj);
                // OpenAI Chat Completions only accepts image_url blocks inside `user` messages.
                if let Some(ref imgs) = m.images {
                    if !imgs.is_empty() {
                        let mut parts = vec![json!({
                            "type": "text",
                            "text": "Captured Wayland screen image from tool result:"
                        })];
                        for b64 in imgs {
                            parts.push(json!({
                                "type": "image_url",
                                "image_url": {
                                    "url": format!("data:image/png;base64,{b64}")
                                }
                            }));
                        }
                        out.push(json!({
                            "role": "user",
                            "content": parts,
                        }));
                    }
                }
                continue;
            }
            if m.role == "user" {
                if let Some(ref imgs) = m.images {
                    if !imgs.is_empty() {
                        let mut parts = vec![json!({
                            "type": "text",
                            "text": m.content,
                        })];
                        for b64 in imgs {
                            parts.push(json!({
                                "type": "image_url",
                                "image_url": {
                                    "url": format!("data:image/png;base64,{b64}")
                                }
                            }));
                        }
                        obj["content"] = Value::Array(parts);
                    }
                }
            }
            out.push(obj);
        }
        out
    }

    async fn stream_openai<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[Value],
        on_token: &mut F,
    ) -> Result<LlmTurnOutcome>
    where
        F: FnMut(&str),
    {
        let base = self.config.endpoint.trim_end_matches('/');
        let url = if base.ends_with("/v1") {
            format!("{base}/chat/completions")
        } else {
            format!("{base}/v1/chat/completions")
        };

        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(ref key) = self.config.api_key {
            if let Ok(val) = HeaderValue::from_str(&format!("Bearer {key}")) {
                headers.insert(AUTHORIZATION, val);
            }
        }

        let formatted_messages = Self::format_openai_messages(messages);
        let mut body = json!({
            "model": self.config.model,
            "messages": formatted_messages,
            "stream": true,
        });

        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
        }

        let mut res = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await?;

        if !res.status().is_success() {
            let status = res.status();
            let err_text = res.text().await.unwrap_or_default();
            return Err(AgentError::Llm(format!("OpenAI HTTP {status}: {err_text}")));
        }

        let mut full_text = String::new();
        let mut pending_calls: BTreeMap<usize, PendingOpenAiToolCall> = BTreeMap::new();
        let mut byte_buffer = Vec::new();

        while let Some(chunk) = res.chunk().await? {
            byte_buffer.extend_from_slice(&chunk);
            while let Some(pos) = byte_buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = byte_buffer.drain(..=pos).collect();
                if let Ok(line_str) = std::str::from_utf8(&line_bytes) {
                    let trimmed = line_str.trim();
                    if !trimmed.is_empty() {
                        Self::process_openai_sse_line_accum(
                            trimmed,
                            &mut full_text,
                            &mut pending_calls,
                            on_token,
                        );
                    }
                }
            }
        }

        if !byte_buffer.is_empty() {
            if let Ok(line_str) = std::str::from_utf8(&byte_buffer) {
                let trimmed = line_str.trim();
                if !trimmed.is_empty() {
                    Self::process_openai_sse_line_accum(
                        trimmed,
                        &mut full_text,
                        &mut pending_calls,
                        on_token,
                    );
                }
            }
        }

        let tool_calls = Self::finalize_openai_tool_calls(pending_calls);

        if tool_calls.is_empty() {
            Ok(LlmTurnOutcome::Finished { full_text })
        } else {
            Ok(LlmTurnOutcome::ToolCalls {
                text: full_text,
                calls: tool_calls,
            })
        }
    }

    fn finalize_openai_tool_calls(
        pending: BTreeMap<usize, PendingOpenAiToolCall>,
    ) -> Vec<LlmToolCall> {
        pending
            .into_values()
            .filter(|p| !p.name.is_empty())
            .map(|p| {
                let arguments = if p.arguments_raw.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str::<Value>(&p.arguments_raw).unwrap_or_else(|_| json!({}))
                };
                LlmToolCall {
                    id: p.id,
                    name: p.name,
                    arguments,
                }
            })
            .collect()
    }

    fn process_openai_sse_line_accum<F>(
        line: &str,
        full_text: &mut String,
        pending_calls: &mut BTreeMap<usize, PendingOpenAiToolCall>,
        on_token: &mut F,
    ) where
        F: FnMut(&str),
    {
        let Some(payload) = line.strip_prefix("data: ") else {
            return;
        };
        let payload = payload.trim();
        if payload == "[DONE]" {
            return;
        }

        if let Ok(val) = serde_json::from_str::<Value>(payload) {
            if let Some(choices) = val.get("choices").and_then(Value::as_array) {
                if let Some(first) = choices.first() {
                    if let Some(delta) = first.get("delta") {
                        if let Some(content) = delta.get("content").and_then(Value::as_str) {
                            if !content.is_empty() {
                                full_text.push_str(content);
                                on_token(content);
                            }
                        }
                        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                            for (pos, call) in calls.iter().enumerate() {
                                let idx = call
                                    .get("index")
                                    .and_then(Value::as_u64)
                                    .and_then(|v| usize::try_from(v).ok())
                                    .unwrap_or(pos);
                                let entry = pending_calls.entry(idx).or_default();
                                if let Some(id) = call.get("id").and_then(Value::as_str) {
                                    if !id.is_empty() {
                                        entry.id = Some(id.to_string());
                                    }
                                }
                                if let Some(func) = call.get("function") {
                                    if let Some(name) = func.get("name").and_then(Value::as_str) {
                                        if !name.is_empty() {
                                            entry.name.push_str(name);
                                        }
                                    }
                                    match func.get("arguments") {
                                        Some(Value::String(fragment)) => {
                                            entry.arguments_raw.push_str(fragment);
                                        }
                                        Some(val) if !val.is_null() => {
                                            if let Ok(s) = serde_json::to_string(val) {
                                                entry.arguments_raw.push_str(&s);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Parses a sequence of `OpenAI` SSE `data: ...` lines into accumulated text and tool calls.
    #[must_use]
    pub fn parse_openai_sse_stream(lines: &[&str]) -> (String, Vec<LlmToolCall>) {
        let mut full_text = String::new();
        let mut pending = BTreeMap::new();
        for line in lines {
            Self::process_openai_sse_line_accum(
                line.trim(),
                &mut full_text,
                &mut pending,
                &mut |_| {},
            );
        }
        (full_text, Self::finalize_openai_tool_calls(pending))
    }

    /// Formats messages and tool definitions into an Anthropic Messages API JSON payload.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn format_anthropic_payload(
        model: &str,
        messages: &[ChatMessage],
        tools: &[Value],
    ) -> Value {
        let mut system_parts = Vec::new();
        let mut formatted_msgs: Vec<Value> = Vec::new();

        for m in messages {
            match m.role.as_str() {
                "system" => {
                    if !m.content.trim().is_empty() {
                        system_parts.push(m.content.clone());
                    }
                }
                "assistant" => {
                    let mut blocks = Vec::new();
                    if !m.content.is_empty() {
                        blocks.push(json!({ "type": "text", "text": m.content }));
                    }
                    if let Some(ref calls) = m.tool_calls {
                        for (idx, tc) in calls.iter().enumerate() {
                            let call_id = tc.id.clone().unwrap_or_else(|| format!("toolu_{idx}"));
                            blocks.push(json!({
                                "type": "tool_use",
                                "id": call_id,
                                "name": tc.name,
                                "input": tc.arguments,
                            }));
                        }
                    }
                    if !blocks.is_empty() {
                        formatted_msgs.push(json!({ "role": "assistant", "content": blocks }));
                    }
                }
                "tool" => {
                    let call_id = m
                        .tool_call_id
                        .clone()
                        .unwrap_or_else(|| "toolu_0".to_string());
                    let tool_content = m
                        .images
                        .as_ref()
                        .filter(|imgs| !imgs.is_empty())
                        .map_or_else(
                            || Value::String(m.content.clone()),
                            |imgs| {
                                let mut blocks = vec![json!({ "type": "text", "text": m.content })];
                                for b64 in imgs {
                                    blocks.push(json!({
                                        "type": "image",
                                        "source": {
                                            "type": "base64",
                                            "media_type": "image/png",
                                            "data": b64,
                                        }
                                    }));
                                }
                                Value::Array(blocks)
                            },
                        );
                    let block = json!({
                        "type": "tool_result",
                        "tool_use_id": call_id,
                        "content": tool_content,
                    });
                    // Merge adjacent tool_result blocks into a single user message per Anthropic schema
                    if let Some(last) = formatted_msgs.last_mut() {
                        if last.get("role").and_then(Value::as_str) == Some("user") {
                            if let Some(arr) = last.get_mut("content").and_then(Value::as_array_mut)
                            {
                                arr.push(block);
                                continue;
                            }
                        }
                    }
                    formatted_msgs.push(json!({ "role": "user", "content": [block] }));
                }
                _ => {
                    let mut blocks = vec![json!({ "type": "text", "text": m.content })];
                    if let Some(ref imgs) = m.images {
                        for b64 in imgs {
                            blocks.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": "image/png",
                                    "data": b64,
                                }
                            }));
                        }
                    }
                    formatted_msgs.push(json!({
                        "role": "user",
                        "content": blocks,
                    }));
                }
            }
        }

        let mut body = json!({
            "model": model,
            "max_tokens": 4096,
            "stream": true,
            "messages": formatted_msgs,
        });
        if !system_parts.is_empty() {
            body["system"] = Value::String(system_parts.join("\n\n"));
        }
        if !tools.is_empty() {
            let anthropic_tools: Vec<Value> = tools
                .iter()
                .filter_map(|t| t.get("function"))
                .map(|f| {
                    json!({
                        "name": f.get("name").and_then(Value::as_str).unwrap_or_default(),
                        "description": f.get("description").and_then(Value::as_str).unwrap_or_default(),
                        "input_schema": f.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})),
                    })
                })
                .collect();
            if !anthropic_tools.is_empty() {
                body["tools"] = Value::Array(anthropic_tools);
            }
        }
        body
    }

    fn process_anthropic_sse_line<F>(
        line: &str,
        full_text: &mut String,
        pending_calls: &mut BTreeMap<usize, PendingOpenAiToolCall>,
        on_token: &mut F,
    ) where
        F: FnMut(&str),
    {
        let Some(payload) = line.strip_prefix("data: ") else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(payload.trim()) else {
            return;
        };
        let event_type = val.get("type").and_then(Value::as_str).unwrap_or_default();
        let idx = val
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0);

        match event_type {
            "content_block_start" => {
                if let Some(block) = val.get("content_block") {
                    if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                        let entry = pending_calls.entry(idx).or_default();
                        entry.id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        if let Some(name) = block.get("name").and_then(Value::as_str) {
                            entry.name = name.to_string();
                        }
                    }
                }
            }
            "content_block_delta" => {
                if let Some(delta) = val.get("delta") {
                    match delta.get("type").and_then(Value::as_str) {
                        Some("text_delta") => {
                            if let Some(text) = delta.get("text").and_then(Value::as_str) {
                                if !text.is_empty() {
                                    full_text.push_str(text);
                                    on_token(text);
                                }
                            }
                        }
                        Some("input_json_delta") => {
                            if let Some(frag) = delta.get("partial_json").and_then(Value::as_str) {
                                pending_calls
                                    .entry(idx)
                                    .or_default()
                                    .arguments_raw
                                    .push_str(frag);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Parses Anthropic SSE lines into accumulated assistant text and `tool_use` calls.
    #[must_use]
    pub fn parse_anthropic_sse_stream(lines: &[&str]) -> (String, Vec<LlmToolCall>) {
        let mut full_text = String::new();
        let mut pending = BTreeMap::new();
        for line in lines {
            Self::process_anthropic_sse_line(
                line.trim(),
                &mut full_text,
                &mut pending,
                &mut |_| {},
            );
        }
        (full_text, Self::finalize_openai_tool_calls(pending))
    }

    async fn stream_anthropic<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[Value],
        on_token: &mut F,
    ) -> Result<LlmTurnOutcome>
    where
        F: FnMut(&str),
    {
        let base = self.config.endpoint.trim_end_matches('/');
        let url = if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        };

        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        if let Some(ref key) = self.config.api_key {
            if let Ok(val) = HeaderValue::from_str(key) {
                headers.insert("x-api-key", val);
            }
        }

        let body = Self::format_anthropic_payload(&self.config.model, messages, tools);
        let mut res = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await?;

        if !res.status().is_success() {
            let status = res.status();
            let err_text = res.text().await.unwrap_or_default();
            return Err(AgentError::Llm(format!(
                "Anthropic HTTP {status}: {err_text}"
            )));
        }

        let mut full_text = String::new();
        let mut pending_calls: BTreeMap<usize, PendingOpenAiToolCall> = BTreeMap::new();
        let mut byte_buffer = Vec::new();

        while let Some(chunk) = res.chunk().await? {
            byte_buffer.extend_from_slice(&chunk);
            while let Some(pos) = byte_buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = byte_buffer.drain(..=pos).collect();
                if let Ok(line_str) = std::str::from_utf8(&line_bytes) {
                    let trimmed = line_str.trim();
                    if !trimmed.is_empty() {
                        Self::process_anthropic_sse_line(
                            trimmed,
                            &mut full_text,
                            &mut pending_calls,
                            on_token,
                        );
                    }
                }
            }
        }

        let tool_calls = Self::finalize_openai_tool_calls(pending_calls);
        if tool_calls.is_empty() {
            Ok(LlmTurnOutcome::Finished { full_text })
        } else {
            Ok(LlmTurnOutcome::ToolCalls {
                text: full_text,
                calls: tool_calls,
            })
        }
    }

    /// Formats messages and tool definitions into a Google Gemini `generateContent` JSON payload.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn format_gemini_payload(messages: &[ChatMessage], tools: &[Value]) -> Value {
        let mut system_parts = Vec::new();
        let mut contents: Vec<Value> = Vec::new();
        let mut id_to_name: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();

        for m in messages {
            match m.role.as_str() {
                "system" => {
                    if !m.content.trim().is_empty() {
                        system_parts.push(m.content.clone());
                    }
                }
                "assistant" => {
                    let mut parts = Vec::new();
                    if !m.content.is_empty() {
                        parts.push(json!({ "text": m.content }));
                    }
                    if let Some(ref calls) = m.tool_calls {
                        for tc in calls {
                            if let Some(ref id) = tc.id {
                                id_to_name.insert(id.clone(), tc.name.clone());
                            }
                            parts.push(json!({
                                "functionCall": {
                                    "name": tc.name,
                                    "args": tc.arguments,
                                }
                            }));
                        }
                    }
                    if !parts.is_empty() {
                        contents.push(json!({ "role": "model", "parts": parts }));
                    }
                }
                "tool" => {
                    let fn_name = m
                        .tool_call_id
                        .as_ref()
                        .and_then(|id| id_to_name.get(id))
                        .cloned()
                        .unwrap_or_else(|| "tool_response".to_string());
                    let parsed_resp = serde_json::from_str::<Value>(&m.content)
                        .unwrap_or_else(|_| json!({ "output": m.content }));
                    let resp_obj = if parsed_resp.is_object() {
                        parsed_resp
                    } else {
                        json!({ "result": parsed_resp })
                    };
                    let mut parts = vec![json!({
                        "functionResponse": {
                            "name": fn_name,
                            "response": resp_obj,
                        }
                    })];
                    if let Some(ref imgs) = m.images {
                        for b64 in imgs {
                            parts.push(json!({
                                "inlineData": {
                                    "mimeType": "image/png",
                                    "data": b64,
                                }
                            }));
                        }
                    }
                    contents.push(json!({
                        "role": "user",
                        "parts": parts,
                    }));
                }
                _ => {
                    let mut parts = vec![json!({ "text": m.content })];
                    if let Some(ref imgs) = m.images {
                        for b64 in imgs {
                            parts.push(json!({
                                "inlineData": {
                                    "mimeType": "image/png",
                                    "data": b64,
                                }
                            }));
                        }
                    }
                    contents.push(json!({
                        "role": "user",
                        "parts": parts,
                    }));
                }
            }
        }

        let mut body = json!({ "contents": contents });
        if !system_parts.is_empty() {
            body["systemInstruction"] = json!({
                "parts": [{ "text": system_parts.join("\n\n") }]
            });
        }
        if !tools.is_empty() {
            let decls: Vec<Value> = tools
                .iter()
                .filter_map(|t| t.get("function"))
                .map(|f| {
                    json!({
                        "name": f.get("name").and_then(Value::as_str).unwrap_or_default(),
                        "description": f.get("description").and_then(Value::as_str).unwrap_or_default(),
                        "parameters": f.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})),
                    })
                })
                .collect();
            if !decls.is_empty() {
                body["tools"] = json!([{ "functionDeclarations": decls }]);
            }
        }
        body
    }

    fn process_gemini_sse_line<F>(
        line: &str,
        full_text: &mut String,
        tool_calls: &mut Vec<LlmToolCall>,
        on_token: &mut F,
    ) where
        F: FnMut(&str),
    {
        let Some(payload) = line.strip_prefix("data: ") else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(payload.trim()) else {
            return;
        };
        let Some(parts) = val
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
        else {
            return;
        };

        for part in parts {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    full_text.push_str(text);
                    on_token(text);
                }
            }
            if let Some(fc) = part.get("functionCall") {
                if let Some(name) = fc.get("name").and_then(Value::as_str) {
                    if !name.is_empty() {
                        let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                        let id = format!("gemini_call_{}", tool_calls.len());
                        tool_calls.push(LlmToolCall {
                            id: Some(id),
                            name: name.to_string(),
                            arguments: args,
                        });
                    }
                }
            }
        }
    }

    /// Parses Gemini SSE lines into accumulated text and `functionCall` invocations.
    #[must_use]
    pub fn parse_gemini_sse_stream(lines: &[&str]) -> (String, Vec<LlmToolCall>) {
        let mut full_text = String::new();
        let mut calls = Vec::new();
        for line in lines {
            Self::process_gemini_sse_line(line.trim(), &mut full_text, &mut calls, &mut |_| {});
        }
        (full_text, calls)
    }

    async fn stream_gemini<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[Value],
        on_token: &mut F,
    ) -> Result<LlmTurnOutcome>
    where
        F: FnMut(&str),
    {
        let base = self.config.endpoint.trim_end_matches('/');
        let url = format!(
            "{base}/v1beta/models/{}:streamGenerateContent?alt=sse",
            self.config.model
        );

        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(ref key) = self.config.api_key {
            if let Ok(val) = HeaderValue::from_str(key) {
                headers.insert("x-goog-api-key", val);
            }
        }

        let body = Self::format_gemini_payload(messages, tools);
        let mut res = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await?;

        if !res.status().is_success() {
            let status = res.status();
            let err_text = res.text().await.unwrap_or_default();
            return Err(AgentError::Llm(format!("Gemini HTTP {status}: {err_text}")));
        }

        let mut full_text = String::new();
        let mut tool_calls = Vec::new();
        let mut byte_buffer = Vec::new();

        while let Some(chunk) = res.chunk().await? {
            byte_buffer.extend_from_slice(&chunk);
            while let Some(pos) = byte_buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = byte_buffer.drain(..=pos).collect();
                if let Ok(line_str) = std::str::from_utf8(&line_bytes) {
                    let trimmed = line_str.trim();
                    if !trimmed.is_empty() {
                        Self::process_gemini_sse_line(
                            trimmed,
                            &mut full_text,
                            &mut tool_calls,
                            on_token,
                        );
                    }
                }
            }
        }

        if tool_calls.is_empty() {
            Ok(LlmTurnOutcome::Finished { full_text })
        } else {
            Ok(LlmTurnOutcome::ToolCalls {
                text: full_text,
                calls: tool_calls,
            })
        }
    }
}

/// Converts an MCP tool definition (`tools/list` entry) into an OpenAI/Ollama function calling schema.
#[must_use]
pub fn mcp_tool_to_function_def(tool: &Value) -> Value {
    let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let parameters = tool
        .get("inputSchema")
        .cloned()
        .unwrap_or_else(|| json!({"type": "object", "properties": {}}));

    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_llm_config_defaults() {
        let config = LlmConfig::default();
        assert_ne!(config.endpoint, "");
        assert_ne!(config.model, "");
        assert_eq!(config.timeout_secs, 180);
    }

    #[test]
    fn test_mcp_tool_conversion() {
        let mcp_tool = json!({
            "name": "network_get_status",
            "description": "Queries NetworkManager",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        });
        let func = mcp_tool_to_function_def(&mcp_tool);
        assert_eq!(func["type"], "function");
        assert_eq!(func["function"]["name"], "network_get_status");
        assert_eq!(func["function"]["description"], "Queries NetworkManager");
        assert_eq!(func["function"]["parameters"]["type"], "object");
    }

    #[test]
    fn test_process_ollama_chunk_content() {
        let chunk = r#"{"model":"qwen","message":{"role":"assistant","content":"System is nominal"},"done":false}"#;
        let mut full_text = String::new();
        let mut tool_calls = Vec::new();
        let mut tokens = Vec::new();

        LlmClient::process_ollama_chunk(chunk, &mut full_text, &mut tool_calls, &mut |tok| {
            tokens.push(tok.to_string());
        });

        assert_eq!(full_text, "System is nominal");
        assert_eq!(tokens, vec!["System is nominal".to_string()]);
        assert_eq!(tool_calls.len(), 0);
    }

    #[test]
    fn test_process_ollama_chunk_tool_call() {
        let chunk = r#"{"model":"qwen","message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"network_get_status","arguments":{}}}]},"done":true}"#;
        let mut full_text = String::new();
        let mut tool_calls = Vec::new();

        LlmClient::process_ollama_chunk(chunk, &mut full_text, &mut tool_calls, &mut |_| {});

        assert_eq!(tool_calls.len(), 1);
        assert_eq!(tool_calls[0].name, "network_get_status");
        assert_eq!(tool_calls[0].arguments, json!({}));
    }

    #[test]
    fn test_process_openai_sse_line() {
        let line = r#"data: {"choices":[{"delta":{"content":"Hello world"}}]}"#;
        let mut full_text = String::new();
        let mut pending = BTreeMap::new();
        let mut tokens = Vec::new();

        LlmClient::process_openai_sse_line_accum(line, &mut full_text, &mut pending, &mut |tok| {
            tokens.push(tok.to_string());
        });

        assert_eq!(full_text, "Hello world");
        assert_eq!(tokens, vec!["Hello world".to_string()]);
    }

    #[test]
    fn test_openai_sse_fragmented_tool_calls_and_message_formatting() {
        let lines = [
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_abc123","type":"function","function":{"name":"systemd_get_unit_logs","arguments":"{\"name\":"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"nginx.service\",\"lines\":10}"}}]}}]}"#,
            "data: [DONE]",
        ];

        let (_text, calls) = LlmClient::parse_openai_sse_stream(&lines);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id.as_deref(), Some("call_abc123"));
        assert_eq!(calls[0].name, "systemd_get_unit_logs");
        assert_eq!(calls[0].arguments["name"], "nginx.service");
        assert_eq!(calls[0].arguments["lines"], 10);

        let history = vec![
            ChatMessage::assistant("", Some(calls)),
            ChatMessage::tool_with_id(Some("call_abc123".to_string()), r#"["ok"]"#),
        ];
        let formatted = LlmClient::format_openai_messages(&history);
        assert_eq!(formatted[0]["tool_calls"][0]["id"], "call_abc123");
        assert_eq!(formatted[0]["tool_calls"][0]["type"], "function");
        assert_eq!(
            formatted[0]["tool_calls"][0]["function"]["name"],
            "systemd_get_unit_logs"
        );
        assert_eq!(formatted[1]["role"], "tool");
        assert_eq!(formatted[1]["tool_call_id"], "call_abc123");
    }

    #[test]
    fn test_anthropic_sse_streaming_and_payload_formatting() {
        let lines = [
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Checking sensors..."}}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_01","name":"display_set_brightness","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"percentage\":"}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"40}"}}"#,
        ];

        let (text, calls) = LlmClient::parse_anthropic_sse_stream(&lines);
        assert_eq!(text, "Checking sensors...");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id.as_deref(), Some("toolu_01"));
        assert_eq!(calls[0].name, "display_set_brightness");
        assert_eq!(calls[0].arguments["percentage"], 40);

        let msgs = vec![
            ChatMessage::system("You are Ship Computer"),
            ChatMessage::user("Dim screen"),
            ChatMessage::assistant("Checking sensors...", Some(calls)),
            ChatMessage::tool_with_id(Some("toolu_01".to_string()), r#"{"ok":true}"#),
        ];
        let tools = vec![mcp_tool_to_function_def(&json!({
            "name": "display_set_brightness",
            "description": "Set brightness",
            "inputSchema": { "type": "object", "properties": { "percentage": { "type": "number" } } }
        }))];
        let payload =
            LlmClient::format_anthropic_payload("claude-sonnet-4-20250514", &msgs, &tools);
        assert_eq!(payload["system"], "You are Ship Computer");
        assert_eq!(payload["tools"][0]["name"], "display_set_brightness");
        assert_eq!(payload["messages"][2]["role"], "user");
        assert_eq!(payload["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(
            payload["messages"][2]["content"][0]["tool_use_id"],
            "toolu_01"
        );
    }

    #[test]
    fn test_gemini_sse_streaming_and_payload_formatting() {
        let lines = [
            r#"data: {"candidates":[{"content":{"role":"model","parts":[{"text":"Inspecting..."},{"functionCall":{"name":"fs_list","args":{"path":"/tmp"}}}]}}]}"#,
        ];

        let (text, calls) = LlmClient::parse_gemini_sse_stream(&lines);
        assert_eq!(text, "Inspecting...");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "fs_list");
        assert_eq!(calls[0].arguments["path"], "/tmp");

        let msgs = vec![
            ChatMessage::system("Ship Computer"),
            ChatMessage::user("List /tmp"),
            ChatMessage::assistant("Inspecting...", Some(calls.clone())),
            ChatMessage::tool_with_id(calls[0].id.clone(), r#"{"entries":[]}"#),
        ];
        let tools = vec![mcp_tool_to_function_def(&json!({
            "name": "fs_list",
            "description": "List directory",
            "inputSchema": { "type": "object", "properties": { "path": { "type": "string" } } }
        }))];
        let payload = LlmClient::format_gemini_payload(&msgs, &tools);
        assert_eq!(
            payload["systemInstruction"]["parts"][0]["text"],
            "Ship Computer"
        );
        assert_eq!(
            payload["tools"][0]["functionDeclarations"][0]["name"],
            "fs_list"
        );
        assert_eq!(
            payload["contents"][2]["parts"][0]["functionResponse"]["name"],
            "fs_list"
        );
    }

    #[test]
    fn test_ollama_payload_formatting_and_num_ctx() {
        let calls = vec![LlmToolCall {
            id: Some("call_1".to_string()),
            name: "theme_set".to_string(),
            arguments: json!({ "preset": "warp_amber" }),
        }];
        let msgs = vec![
            ChatMessage::system("Ship Computer"),
            ChatMessage::user("Switch to amber"),
            ChatMessage::assistant("", Some(calls)),
            ChatMessage::tool(r#"{"name":"warp_amber"}"#),
        ];
        let tools = vec![mcp_tool_to_function_def(&json!({
            "name": "theme_set",
            "description": "Update live theme",
            "inputSchema": { "type": "object", "properties": { "preset": { "type": "string" } } }
        }))];

        let payload = LlmClient::format_ollama_payload("qwen2.5:3b", &msgs, &tools, 16_384);
        assert_eq!(payload["options"]["num_ctx"], 16_384);
        assert_eq!(payload["messages"][2]["tool_calls"][0]["type"], "function");
        assert_eq!(
            payload["messages"][2]["tool_calls"][0]["function"]["name"],
            "theme_set"
        );
        assert_eq!(
            payload["messages"][2]["tool_calls"][0]["function"]["arguments"]["preset"],
            "warp_amber"
        );
        assert_eq!(payload["tools"][0]["function"]["name"], "theme_set");
    }

    #[test]
    fn test_multimodal_vision_payloads_all_four_providers() {
        let fake_b64 = "iVBORw0KGgo=".to_string();
        let calls = vec![LlmToolCall {
            id: Some("call_vis_1".to_string()),
            name: "screen_capture".to_string(),
            arguments: json!({}),
        }];
        let msgs = vec![
            ChatMessage::system("Ship Computer"),
            ChatMessage::user_with_images("What is on screen?", vec![fake_b64.clone()]),
            ChatMessage::assistant("", Some(calls)),
            ChatMessage::tool_with_images(
                Some("call_vis_1".to_string()),
                r#"{"width":1920,"height":1080}"#,
                vec![fake_b64.clone()],
            ),
        ];

        // 1. Ollama
        let ollama = LlmClient::format_ollama_messages(&msgs);
        assert_eq!(ollama[1]["images"][0], fake_b64);
        assert_eq!(ollama[3]["images"][0], fake_b64);

        // 2. OpenAI (user inline + synthetic user follow-up after tool message)
        let openai = LlmClient::format_openai_messages(&msgs);
        assert_eq!(openai[1]["content"][1]["type"], "image_url");
        assert_eq!(openai[3]["role"], "tool");
        assert_eq!(openai[4]["role"], "user");
        assert_eq!(
            openai[4]["content"][1]["image_url"]["url"],
            format!("data:image/png;base64,{fake_b64}")
        );

        // 3. Anthropic (image block inside user and inside tool_result content array)
        let anthropic = LlmClient::format_anthropic_payload("claude-sonnet-4", &msgs, &[]);
        assert_eq!(anthropic["messages"][0]["content"][1]["type"], "image");
        assert_eq!(
            anthropic["messages"][2]["content"][0]["content"][1]["source"]["data"],
            fake_b64
        );

        // 4. Gemini (inlineData parts)
        let gemini = LlmClient::format_gemini_payload(&msgs, &[]);
        assert_eq!(
            gemini["contents"][0]["parts"][1]["inlineData"]["data"],
            fake_b64
        );
        assert_eq!(
            gemini["contents"][2]["parts"][1]["inlineData"]["mimeType"],
            "image/png"
        );
    }
}
