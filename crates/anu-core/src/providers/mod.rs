//! Unified BYOK LLM provider trait, error mapping, secret redaction, and adapters.

pub mod anthropic;
pub mod gemini;
pub mod openai_compat;
pub mod sse;

use async_trait::async_trait;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ApiFormat {
    #[serde(rename = "openai-compatible")]
    OpenAiCompatible,
    #[serde(rename = "gemini")]
    Gemini,
    #[serde(rename = "anthropic")]
    Anthropic,
}

impl ApiFormat {
    pub const ALL: [ApiFormat; 3] = [
        ApiFormat::OpenAiCompatible,
        ApiFormat::Gemini,
        ApiFormat::Anthropic,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            ApiFormat::OpenAiCompatible => "openai-compatible",
            ApiFormat::Gemini => "gemini",
            ApiFormat::Anthropic => "anthropic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ApiFormat::OpenAiCompatible => "OpenAI-compatible",
            ApiFormat::Gemini => "Gemini",
            ApiFormat::Anthropic => "Anthropic",
        }
    }
}

impl std::fmt::Display for ApiFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    pub supports_tools: bool,
    pub supports_vision: bool,
    pub context_length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model_id: String,
    pub messages: Vec<ChatMessage>,
    pub system_prompt: Option<String>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Token(String),
    Done { usage: Option<Usage> },
    Error(ProviderError),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProviderError {
    #[error("authentication error ({status}): {message}", status = status.map(|s| s.to_string()).unwrap_or_else(|| String::from("auth")))]
    Auth { status: Option<u16>, message: String },
    #[error("rate limit exceeded: {message}")]
    RateLimit {
        retry_after: Option<u64>,
        message: String,
    },
    #[error("network error: {message}")]
    Network { message: String },
    #[error("server error ({status}): {message}", status = status.map(|s| s.to_string()).unwrap_or_else(|| String::from("5xx")))]
    Server { status: Option<u16>, message: String },
    #[error("bad request ({status}): {message}", status = status.map(|s| s.to_string()).unwrap_or_else(|| String::from("4xx")))]
    BadRequest { status: Option<u16>, message: String },
    #[error("request cancelled")]
    Cancelled,
}

/// Removes any occurrence of `secret` from `input` so API keys never leak into
/// user-visible error messages or logs.
pub fn redact_secret(input: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return input.to_owned();
    }
    let mut out = input.replace(trimmed, "[REDACTED]");
    // Also guard against common URL-encoded variants if a server echoes query strings.
    if let Ok(encoded) = url_encode_minimal(trimmed) {
        if !encoded.is_empty() && encoded != trimmed {
            out = out.replace(&encoded, "[REDACTED]");
        }
    }
    out
}

fn url_encode_minimal(s: &str) -> Result<String, ()> {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            other => {
                out.push_str(&format!("%{other:02X}"));
            }
        }
    }
    Ok(out)
}

pub fn parse_retry_after(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|s| s.parse::<u64>().ok())
}

fn extract_error_message(body: &str, max_len: usize) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::from("empty error response");
    }

    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        {
            return truncate_chars(msg, max_len);
        }
        if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
            return truncate_chars(msg, max_len);
        }
        if let Some(msg) = val.get("error").and_then(|e| e.as_str()) {
            return truncate_chars(msg, max_len);
        }
    }

    truncate_chars(trimmed, max_len)
}

fn truncate_chars(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_len).collect();
        out.push('…');
        out
    }
}

pub fn map_http_error(
    status: u16,
    headers: &HeaderMap,
    body: &str,
    api_key: &str,
) -> ProviderError {
    let raw_msg = extract_error_message(body, 280);
    let message = redact_secret(&raw_msg, api_key);

    match status {
        401 | 403 => ProviderError::Auth {
            status: Some(status),
            message,
        },
        429 => ProviderError::RateLimit {
            retry_after: parse_retry_after(headers),
            message,
        },
        408 => ProviderError::Network { message },
        500..=599 => ProviderError::Server {
            status: Some(status),
            message,
        },
        _ => ProviderError::BadRequest {
            status: Some(status),
            message,
        },
    }
}

pub fn map_reqwest_error(err: reqwest::Error, api_key: &str) -> ProviderError {
    let without_url = err.without_url().to_string();
    ProviderError::Network {
        message: redact_secret(&without_url, api_key),
    }
}

/// Sends an HTTP request while allowing immediate cancellation via `cancel_rx`.
pub(crate) async fn send_cancellable(
    builder: reqwest::RequestBuilder,
    cancel_rx: &mut watch::Receiver<bool>,
    api_key: &str,
) -> Result<reqwest::Response, ProviderError> {
    if *cancel_rx.borrow() {
        return Err(ProviderError::Cancelled);
    }

    let fut = builder.send();
    tokio::pin!(fut);

    loop {
        tokio::select! {
            changed = cancel_rx.changed() => {
                if changed.is_ok() && *cancel_rx.borrow() {
                    return Err(ProviderError::Cancelled);
                }
                if changed.is_err() {
                    return fut.await.map_err(|e| map_reqwest_error(e, api_key));
                }
            }
            res = &mut fut => {
                return res.map_err(|e| map_reqwest_error(e, api_key));
            }
        }
    }
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn id(&self) -> &str;
    fn models(&self) -> Vec<ModelInfo>;
    async fn stream(
        &self,
        req: ChatRequest,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<mpsc::Receiver<StreamEvent>, ProviderError>;
}

/// Constructs a concrete direct-to-provider client from a BYOK configuration.
pub fn build_provider(
    id: String,
    format: ApiFormat,
    base_url: String,
    api_key: String,
    model: String,
) -> Arc<dyn Provider> {
    let client = reqwest::Client::builder()
        .user_agent("Anu-Desktop/0.1")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    match format {
        ApiFormat::OpenAiCompatible => Arc::new(openai_compat::OpenAiCompatProvider {
            id,
            base_url,
            api_key,
            model,
            client,
        }),
        ApiFormat::Gemini => Arc::new(gemini::GeminiProvider {
            id,
            base_url,
            api_key,
            model,
            client,
        }),
        ApiFormat::Anthropic => Arc::new(anthropic::AnthropicProvider {
            id,
            base_url,
            api_key,
            model,
            client,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{ProviderError, map_http_error, redact_secret};
    use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};

    #[test]
    fn maps_http_status_codes_and_redacts_api_keys() {
        let key = "sk-super-secret-value-999";
        let mut headers = HeaderMap::new();

        let e401 = map_http_error(401, &headers, &format!("Invalid key: {key}"), key);
        assert!(matches!(e401, ProviderError::Auth { status: Some(401), .. }));
        assert!(!e401.to_string().contains(key));

        let e403 = map_http_error(403, &headers, &format!("Forbidden for {key}"), key);
        assert!(matches!(e403, ProviderError::Auth { status: Some(403), .. }));
        assert!(!e403.to_string().contains(key));

        headers.insert(RETRY_AFTER, HeaderValue::from_static("17"));
        let e429 = map_http_error(
            429,
            &headers,
            &format!("{{\"error\":{{\"message\":\"Rate limited {key}\"}}}}"),
            key,
        );
        assert!(matches!(
            e429,
            ProviderError::RateLimit {
                retry_after: Some(17),
                ..
            }
        ));
        assert!(!e429.to_string().contains(key));

        let e500 = map_http_error(500, &headers, &format!("Upstream boom {key}"), key);
        assert!(matches!(e500, ProviderError::Server { status: Some(500), .. }));
        assert!(!e500.to_string().contains(key));

        let e400 = map_http_error(400, &headers, &format!("Bad param with {key}"), key);
        assert!(matches!(
            e400,
            ProviderError::BadRequest { status: Some(400), .. }
        ));
        assert!(!e400.to_string().contains(key));
    }

    #[test]
    fn redacts_raw_and_url_encoded_secret() {
        let key = "AIza+secret/key=123";
        let raw = format!("echoed {key} and AIza%2Bsecret%2Fkey%3D123");
        let clean = redact_secret(&raw, key);
        assert!(!clean.contains("secret"));
        assert_eq!(clean, "echoed [REDACTED] and [REDACTED]");
    }
}
