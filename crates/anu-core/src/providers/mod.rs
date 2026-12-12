//! Unified BYOK LLM provider trait and format implementations.

pub mod anthropic;
pub mod gemini;
pub mod openai_compat;
pub mod sse;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiFormat {
    OpenAiCompatible,
    Gemini,
    Anthropic,
}

impl ApiFormat {
    pub const ALL: [ApiFormat; 3] = [
        ApiFormat::OpenAiCompatible,
        ApiFormat::Gemini,
        ApiFormat::Anthropic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ApiFormat::OpenAiCompatible => "OpenAI-compatible",
            ApiFormat::Gemini => "Gemini",
            ApiFormat::Anthropic => "Anthropic",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            ApiFormat::OpenAiCompatible => "https://openrouter.ai/api/v1",
            ApiFormat::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            ApiFormat::Anthropic => "https://api.anthropic.com",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            ApiFormat::OpenAiCompatible => "meta-llama/llama-3.3-70b-instruct",
            ApiFormat::Gemini => "gemini-2.5-flash",
            ApiFormat::Anthropic => "claude-sonnet-4-20250514",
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub system_prompt: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone)]
pub enum StreamEvent {
    Token(String),
    Usage(Usage),
    Done,
    Error(String),
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider configuration error: {0}")]
    Config(String),
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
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
