//! LLM inference client and autonomous tool-calling engine for `agent-bridge`.

use crate::error::{AgentError, Result};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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

impl Default for LlmConfig {
    fn default() -> Self {
        let endpoint = std::env::var("ISOLINEAR_LLM_URL")
            .or_else(|_| std::env::var("OLLAMA_HOST"))
            .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string());

        let model = std::env::var("ISOLINEAR_LLM_MODEL")
            .or_else(|_| std::env::var("OLLAMA_MODEL"))
            .unwrap_or_else(|_| "qwen2.5-coder:latest".to_string());

        let api_key = std::env::var("ISOLINEAR_LLM_API_KEY")
            .or_else(|_| std::env::var("OPENAI_API_KEY"))
            .ok()
            .filter(|k| !k.is_empty());

        let provider = match std::env::var("ISOLINEAR_LLM_PROVIDER")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "openai" | "v1" => LlmProvider::OpenAi,
            _ => {
                if endpoint.contains("/v1") {
                    LlmProvider::OpenAi
                } else {
                    LlmProvider::Ollama
                }
            }
        };

        Self {
            endpoint,
            model,
            api_key,
            provider,
            timeout_secs: 120,
        }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<LlmToolCall>>,
}

impl ChatMessage {
    /// Creates a system instruction message.
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
            tool_calls: None,
        }
    }

    /// Creates a user input message.
    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
            tool_calls: None,
        }
    }

    /// Creates an assistant response message.
    #[must_use]
    pub fn assistant(content: impl Into<String>, tool_calls: Option<Vec<LlmToolCall>>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            tool_calls,
        }
    }

    /// Creates a tool response message with execution output.
    #[must_use]
    pub fn tool(content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            tool_calls: None,
        }
    }
}

/// An individual tool call requested by the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmToolCall {
    /// Target tool name.
    pub name: String,
    /// Arguments provided as structured JSON.
    pub arguments: Value,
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
        }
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

        let mut body = json!({
            "model": self.config.model,
            "messages": messages,
            "stream": true,
        });

        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
        }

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
                        if let Some(func) = call.get("function") {
                            let name = func
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let arguments =
                                func.get("arguments").cloned().unwrap_or_else(|| json!({}));
                            if !name.is_empty() {
                                tool_calls.push(LlmToolCall { name, arguments });
                            }
                        }
                    }
                }
            }
        }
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

        let mut body = json!({
            "model": self.config.model,
            "messages": messages,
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
        let mut tool_calls = Vec::new();
        let mut byte_buffer = Vec::new();

        while let Some(chunk) = res.chunk().await? {
            byte_buffer.extend_from_slice(&chunk);
            while let Some(pos) = byte_buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = byte_buffer.drain(..=pos).collect();
                if let Ok(line_str) = std::str::from_utf8(&line_bytes) {
                    let trimmed = line_str.trim();
                    if !trimmed.is_empty() {
                        Self::process_openai_sse_line(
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
                    Self::process_openai_sse_line(
                        trimmed,
                        &mut full_text,
                        &mut tool_calls,
                        on_token,
                    );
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

    fn process_openai_sse_line<F>(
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
                            for call in calls {
                                if let Some(func) = call.get("function") {
                                    let name = func
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                    let arguments = match func.get("arguments") {
                                        Some(Value::String(s)) => serde_json::from_str::<Value>(s)
                                            .unwrap_or_else(|_| json!({})),
                                        Some(val) => val.clone(),
                                        None => json!({}),
                                    };
                                    if !name.is_empty() {
                                        tool_calls.push(LlmToolCall { name, arguments });
                                    }
                                }
                            }
                        }
                    }
                }
            }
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
        assert!(!config.endpoint.is_empty());
        assert!(!config.model.is_empty());
        assert_eq!(config.timeout_secs, 120);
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
        assert!(tool_calls.is_empty());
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
        let mut tool_calls = Vec::new();
        let mut tokens = Vec::new();

        LlmClient::process_openai_sse_line(line, &mut full_text, &mut tool_calls, &mut |tok| {
            tokens.push(tok.to_string());
        });

        assert_eq!(full_text, "Hello world");
        assert_eq!(tokens, vec!["Hello world".to_string()]);
    }
}
