//! OpenAI-compatible streaming provider (OpenRouter, Groq, Ollama, OpenAI, custom URLs).

use super::sse::SseParser;
use super::{ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage};
use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

pub struct OpenAiCompatProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub client: reqwest::Client,
}

#[derive(Serialize)]
struct OpenAiRequest<'a> {
    model: &'a str,
    messages: Vec<OpenAiMessage<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
}

#[derive(Serialize)]
struct OpenAiMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct OpenAiChunk {
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    delta: Option<OpenAiDelta>,
}

#[derive(Deserialize)]
struct OpenAiDelta {
    content: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
}

#[async_trait]
impl Provider for OpenAiCompatProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: self.model.clone(),
            label: self.model.clone(),
            supports_tools: true,
            supports_vision: false,
            context_length: 128_000,
        }]
    }

    async fn stream(
        &self,
        req: ChatRequest,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<mpsc::Receiver<StreamEvent>, ProviderError> {
        let base = self.base_url.trim_end_matches('/');
        if base.is_empty() {
            return Err(ProviderError::Config("Base URL is required".into()));
        }
        let endpoint = if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{base}/chat/completions")
        };

        let mut messages = Vec::new();
        if let Some(ref sys) = req.system_prompt {
            if !sys.trim().is_empty() {
                messages.push(OpenAiMessage {
                    role: "system",
                    content: sys.as_str(),
                });
            }
        }
        for msg in &req.messages {
            let role = match msg.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            messages.push(OpenAiMessage {
                role,
                content: msg.content.as_str(),
            });
        }

        let payload = OpenAiRequest {
            model: &req.model,
            messages,
            stream: true,
            temperature: req.temperature,
            max_tokens: req.max_tokens,
        };

        let mut builder = self.client.post(&endpoint).json(&payload);
        if !self.api_key.trim().is_empty() {
            builder = builder.bearer_auth(self.api_key.trim());
        }

        let response = builder.send().await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(ProviderError::Http {
                status: status.as_u16(),
                body,
            });
        }

        let (tx, rx) = mpsc::channel(64);
        let mut byte_stream = response.bytes_stream();

        tokio::spawn(async move {
            let mut parser = SseParser::default();
            loop {
                tokio::select! {
                    _ = cancel_rx.changed() => {
                        if *cancel_rx.borrow() {
                            let _ = tx.send(StreamEvent::Done).await;
                            break;
                        }
                    }
                    maybe_chunk = byte_stream.next() => {
                        match maybe_chunk {
                            Some(Ok(bytes)) => {
                                for raw in parser.push_bytes(&bytes) {
                                    if raw.trim() == "[DONE]" {
                                        let _ = tx.send(StreamEvent::Done).await;
                                        return;
                                    }
                                    if let Ok(parsed) = serde_json::from_str::<OpenAiChunk>(&raw) {
                                        if let Some(usage) = parsed.usage {
                                            let _ = tx.send(StreamEvent::Usage(Usage {
                                                input_tokens: usage.prompt_tokens.unwrap_or(0),
                                                output_tokens: usage.completion_tokens.unwrap_or(0),
                                            })).await;
                                        }
                                        for choice in parsed.choices {
                                            if let Some(delta) = choice.delta {
                                                if let Some(content) = delta.content {
                                                    if !content.is_empty() && tx.send(StreamEvent::Token(content)).await.is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Some(Err(err)) => {
                                let _ = tx.send(StreamEvent::Error(err.to_string())).await;
                                break;
                            }
                            None => {
                                if let Some(raw) = parser.flush() {
                                    if raw.trim() != "[DONE]" {
                                        if let Ok(parsed) = serde_json::from_str::<OpenAiChunk>(&raw) {
                                            for choice in parsed.choices {
                                                if let Some(content) = choice.delta.and_then(|d| d.content) {
                                                    let _ = tx.send(StreamEvent::Token(content)).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                let _ = tx.send(StreamEvent::Done).await;
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok(rx)
    }
}
