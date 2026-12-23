//! OpenAI-compatible streaming provider (OpenAI, OpenRouter, Groq, Ollama, custom URLs).
//!
//! Sends `POST {base_url}/chat/completions` with `stream: true` and
//! `stream_options: { "include_usage": true }`, parsing SSE `data:` chunks
//! until `[DONE]` (or `finish_reason` followed by EOF).

use super::sse::SseParser;
use super::{
    ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage, map_http_error,
    map_reqwest_error, redact_secret, send_cancellable,
};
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
    stream_options: StreamOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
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
    error: Option<OpenAiStreamError>,
}

#[derive(Deserialize)]
struct OpenAiStreamError {
    message: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    code: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    delta: Option<OpenAiDelta>,
    finish_reason: Option<String>,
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

fn map_stream_error(err: OpenAiStreamError, api_key: &str) -> ProviderError {
    let message = redact_secret(
        err.message.as_deref().unwrap_or("streaming error"),
        api_key,
    );
    let kind = err.kind.as_deref().unwrap_or("");
    let code_str = err.code.as_ref().map(|v| v.to_string()).unwrap_or_default();

    if kind.contains("rate_limit") || code_str.contains("rate_limit") {
        ProviderError::RateLimit {
            retry_after: None,
            message,
        }
    } else if kind.contains("auth") || code_str.contains("invalid_api_key") {
        ProviderError::Auth {
            status: None,
            message,
        }
    } else if kind.contains("invalid_request") {
        ProviderError::BadRequest {
            status: None,
            message,
        }
    } else {
        ProviderError::Server {
            status: None,
            message,
        }
    }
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
            return Err(ProviderError::BadRequest {
                status: None,
                message: String::from("Base URL is required"),
            });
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
            model: &req.model_id,
            messages,
            stream: true,
            stream_options: StreamOptions {
                include_usage: true,
            },
            temperature: req.temperature,
            max_tokens: req.max_output_tokens,
        };

        let mut builder = self.client.post(&endpoint).json(&payload);
        if !self.api_key.trim().is_empty() {
            builder = builder.bearer_auth(self.api_key.trim());
        }

        let response = send_cancellable(builder, &mut cancel_rx, &self.api_key).await?;
        let status = response.status();
        if !status.is_success() {
            let headers = response.headers().clone();
            let body = response.text().await.unwrap_or_default();
            return Err(map_http_error(
                status.as_u16(),
                &headers,
                &body,
                &self.api_key,
            ));
        }

        let (tx, rx) = mpsc::channel(64);
        let api_key = self.api_key.clone();
        let mut byte_stream = response.bytes_stream();

        tokio::spawn(async move {
            let mut parser = SseParser::default();
            let mut latest_usage: Option<Usage> = None;
            let mut saw_finish = false;

            loop {
                tokio::select! {
                    _ = tx.closed() => {
                        // Stream consumer dropped receiver; abort HTTP request immediately.
                        break;
                    }
                    _ = cancel_rx.changed() => {
                        if *cancel_rx.borrow() {
                            let _ = tx.send(StreamEvent::Error(ProviderError::Cancelled)).await;
                            break;
                        }
                    }
                    maybe_chunk = byte_stream.next() => {
                        match maybe_chunk {
                            Some(Ok(bytes)) => {
                                for sse_event in parser.push_bytes(&bytes) {
                                    if sse_event.data.trim() == "[DONE]" {
                                        let _ = tx.send(StreamEvent::Done { usage: latest_usage }).await;
                                        return;
                                    }
                                    if let Ok(parsed) = serde_json::from_str::<OpenAiChunk>(&sse_event.data) {
                                        if let Some(err) = parsed.error {
                                            let _ = tx.send(StreamEvent::Error(map_stream_error(err, &api_key))).await;
                                            return;
                                        }
                                        if let Some(usage) = parsed.usage {
                                            latest_usage = Some(Usage {
                                                input_tokens: usage.prompt_tokens.unwrap_or(0),
                                                output_tokens: usage.completion_tokens.unwrap_or(0),
                                            });
                                        }
                                        for choice in parsed.choices {
                                            if choice.finish_reason.is_some() {
                                                saw_finish = true;
                                            }
                                            if let Some(delta) = choice.delta {
                                                if let Some(content) = delta.content {
                                                    if !content.is_empty()
                                                        && tx.send(StreamEvent::Token(content)).await.is_err()
                                                    {
                                                        return;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Some(Err(err)) => {
                                let _ = tx.send(StreamEvent::Error(map_reqwest_error(err, &api_key))).await;
                                break;
                            }
                            None => {
                                if let Some(sse_event) = parser.flush() {
                                    if sse_event.data.trim() == "[DONE]" {
                                        let _ = tx.send(StreamEvent::Done { usage: latest_usage }).await;
                                        return;
                                    }
                                    if let Ok(parsed) = serde_json::from_str::<OpenAiChunk>(&sse_event.data) {
                                        if let Some(err) = parsed.error {
                                            let _ = tx.send(StreamEvent::Error(map_stream_error(err, &api_key))).await;
                                            return;
                                        }
                                        if let Some(usage) = parsed.usage {
                                            latest_usage = Some(Usage {
                                                input_tokens: usage.prompt_tokens.unwrap_or(0),
                                                output_tokens: usage.completion_tokens.unwrap_or(0),
                                            });
                                        }
                                        for choice in parsed.choices {
                                            if choice.finish_reason.is_some() {
                                                saw_finish = true;
                                            }
                                            if let Some(content) = choice.delta.and_then(|d| d.content) {
                                                if !content.is_empty()
                                                    && tx.send(StreamEvent::Token(content)).await.is_err()
                                                {
                                                    return;
                                                }
                                            }
                                        }
                                    }
                                }
                                if saw_finish {
                                    let _ = tx.send(StreamEvent::Done { usage: latest_usage }).await;
                                } else {
                                    let _ = tx
                                        .send(StreamEvent::Error(ProviderError::Network {
                                            message: String::from(
                                                "stream disconnected before completion",
                                            ),
                                        }))
                                        .await;
                                }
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
