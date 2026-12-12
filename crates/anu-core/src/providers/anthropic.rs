//! Direct Anthropic Messages API SSE streaming provider.

use super::sse::SseParser;
use super::{ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage};
use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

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
    delta: Option<AnthropicDelta>,
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    text: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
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
            return Err(ProviderError::Config("Anthropic API key is required".into()));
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
            model: &req.model,
            max_tokens: req.max_tokens.unwrap_or(4096),
            system: req.system_prompt.as_deref().filter(|s| !s.trim().is_empty()),
            messages,
            stream: true,
        };

        let response = self
            .client
            .post(&endpoint)
            .header("x-api-key", self.api_key.trim())
            .header("anthropic-version", "2023-06-01")
            .json(&payload)
            .send()
            .await?;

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
                                    if let Ok(ev) = serde_json::from_str::<AnthropicEvent>(&raw) {
                                        match ev.kind.as_str() {
                                            "content_block_delta" => {
                                                if let Some(text) = ev.delta.and_then(|d| d.text) {
                                                    if !text.is_empty() && tx.send(StreamEvent::Token(text)).await.is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                            "message_delta" => {
                                                if let Some(usage) = ev.usage {
                                                    let _ = tx.send(StreamEvent::Usage(Usage {
                                                        input_tokens: usage.input_tokens.unwrap_or(0),
                                                        output_tokens: usage.output_tokens.unwrap_or(0),
                                                    })).await;
                                                }
                                            }
                                            "message_stop" => {
                                                let _ = tx.send(StreamEvent::Done).await;
                                                return;
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            Some(Err(err)) => {
                                let _ = tx.send(StreamEvent::Error(err.to_string())).await;
                                break;
                            }
                            None => {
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
