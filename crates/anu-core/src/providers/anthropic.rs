//! Direct Anthropic Messages API SSE streaming provider.
//!
//! Sends `POST {base_url}/v1/messages` with required `x-api-key`,
//! `anthropic-version: 2023-06-01`, and `max_tokens`.

use super::sse::SseParser;
use super::{
    ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage, map_http_error,
    map_reqwest_error, redact_secret, send_cancellable,
};
use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

pub const ANTHROPIC_API_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u32 = 4096;

pub struct AnthropicProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub client: reqwest::Client,
}

#[derive(Serialize)]
struct AnthropicRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<&'a str>,
    messages: Vec<AnthropicMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    stream: bool,
}

#[derive(Serialize)]
struct AnthropicMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct AnthropicEvent {
    #[serde(rename = "type")]
    kind: String,
    message: Option<AnthropicStartMessage>,
    delta: Option<AnthropicDelta>,
    usage: Option<AnthropicUsage>,
    error: Option<AnthropicErrorBody>,
}

#[derive(Deserialize)]
struct AnthropicStartMessage {
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct AnthropicErrorBody {
    #[serde(rename = "type")]
    kind: Option<String>,
    message: Option<String>,
}

fn map_anthropic_stream_error(err: AnthropicErrorBody, api_key: &str) -> ProviderError {
    let message = redact_secret(
        err.message.as_deref().unwrap_or("Anthropic streaming error"),
        api_key,
    );
    match err.kind.as_deref() {
        Some("authentication_error" | "permission_error") => ProviderError::Auth {
            status: None,
            message,
        },
        Some("rate_limit_error") => ProviderError::RateLimit {
            retry_after: None,
            message,
        },
        Some("invalid_request_error") => ProviderError::BadRequest {
            status: None,
            message,
        },
        Some("overloaded_error") => ProviderError::Server {
            status: Some(529),
            message,
        },
        _ => ProviderError::Server {
            status: None,
            message,
        },
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: self.model.clone(),
            label: self.model.clone(),
            supports_tools: true,
            supports_vision: true,
            context_length: 200_000,
        }]
    }

    async fn stream(
        &self,
        req: ChatRequest,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<mpsc::Receiver<StreamEvent>, ProviderError> {
        if self.api_key.trim().is_empty() {
            return Err(ProviderError::Auth {
                status: None,
                message: String::from("Anthropic API key is required"),
            });
        }
        let base = if self.base_url.trim().is_empty() {
            "https://api.anthropic.com"
        } else {
            self.base_url.trim_end_matches('/')
        };
        let endpoint = if base.ends_with("/v1/messages") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        };

        let messages = req
            .messages
            .iter()
            .filter(|m| !matches!(m.role, Role::System))
            .map(|m| AnthropicMessage {
                role: match m.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "user",
                },
                content: m.content.as_str(),
            })
            .collect();

        let payload = AnthropicRequest {
            model: &req.model_id,
            max_tokens: req.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
            system: req.system_prompt.as_deref().filter(|s| !s.trim().is_empty()),
            messages,
            temperature: req.temperature,
            stream: true,
        };

        let builder = self
            .client
            .post(&endpoint)
            .header("x-api-key", self.api_key.trim())
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .json(&payload);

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
            let mut usage = Usage::default();
            let mut has_usage = false;
            let mut saw_stop = false;

            loop {
                tokio::select! {
                    _ = tx.closed() => {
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
                                    if let Ok(ev) = serde_json::from_str::<AnthropicEvent>(&sse_event.data) {
                                        let kind = sse_event.event.as_deref().unwrap_or(ev.kind.as_str());
                                        match kind {
                                            "message_start" => {
                                                if let Some(u) = ev.message.and_then(|m| m.usage) {
                                                    if let Some(inp) = u.input_tokens {
                                                        usage.input_tokens = inp;
                                                        has_usage = true;
                                                    }
                                                    if let Some(out) = u.output_tokens {
                                                        usage.output_tokens = out;
                                                        has_usage = true;
                                                    }
                                                }
                                            }
                                            "content_block_delta" => {
                                                if let Some(delta) = ev.delta {
                                                    let is_text = delta
                                                        .kind
                                                        .as_deref()
                                                        .is_none_or(|t| t == "text_delta");
                                                    if is_text {
                                                        if let Some(text) = delta.text {
                                                            if !text.is_empty()
                                                                && tx.send(StreamEvent::Token(text)).await.is_err()
                                                            {
                                                                return;
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            "message_delta" => {
                                                if let Some(u) = ev.usage {
                                                    if let Some(inp) = u.input_tokens {
                                                        usage.input_tokens = inp;
                                                        has_usage = true;
                                                    }
                                                    if let Some(out) = u.output_tokens {
                                                        usage.output_tokens = out;
                                                        has_usage = true;
                                                    }
                                                }
                                            }
                                            "message_stop" => {
                                                let _ = tx
                                                    .send(StreamEvent::Done {
                                                        usage: has_usage.then_some(usage),
                                                    })
                                                    .await;
                                                return;
                                            }
                                            "error" => {
                                                let err = ev.error.unwrap_or(AnthropicErrorBody {
                                                    kind: None,
                                                    message: Some(String::from("unknown streaming error")),
                                                });
                                                let _ = tx
                                                    .send(StreamEvent::Error(map_anthropic_stream_error(err, &api_key)))
                                                    .await;
                                                return;
                                            }
                                            _ => {}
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
                                    if let Ok(ev) = serde_json::from_str::<AnthropicEvent>(&sse_event.data) {
                                        let kind = sse_event.event.as_deref().unwrap_or(ev.kind.as_str());
                                        if kind == "message_stop" {
                                            saw_stop = true;
                                        } else if kind == "error" {
                                            let err = ev.error.unwrap_or(AnthropicErrorBody {
                                                kind: None,
                                                message: Some(String::from("unknown streaming error")),
                                            });
                                            let _ = tx
                                                .send(StreamEvent::Error(map_anthropic_stream_error(err, &api_key)))
                                                .await;
                                            return;
                                        }
                                    }
                                }
                                if saw_stop {
                                    let _ = tx
                                        .send(StreamEvent::Done {
                                            usage: has_usage.then_some(usage),
                                        })
                                        .await;
                                } else {
                                    let _ = tx
                                        .send(StreamEvent::Error(ProviderError::Network {
                                            message: String::from(
                                                "stream disconnected before message_stop",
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
