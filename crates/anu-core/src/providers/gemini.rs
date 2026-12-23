//! Direct Google Gemini REST API SSE streaming provider.
//!
//! Uses `POST {base_url}/models/{model}:streamGenerateContent?alt=sse` with the
//! API key passed strictly in the `x-goog-api-key` HTTP header (never in URL).

use super::sse::SseParser;
use super::{
    ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage, map_http_error,
    map_reqwest_error, redact_secret, send_cancellable,
};
use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

pub struct GeminiProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub client: reqwest::Client,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiRequest<'a> {
    contents: Vec<GeminiContent<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<GeminiSystemInstruction<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    generation_config: Option<GeminiGenerationConfig>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiGenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
}

#[derive(Serialize)]
struct GeminiSystemInstruction<'a> {
    parts: Vec<GeminiPart<'a>>,
}

#[derive(Serialize)]
struct GeminiContent<'a> {
    role: &'a str,
    parts: Vec<GeminiPart<'a>>,
}

#[derive(Serialize)]
struct GeminiPart<'a> {
    text: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiChunk {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    usage_metadata: Option<GeminiUsage>,
    error: Option<GeminiStreamError>,
}

#[derive(Deserialize)]
struct GeminiStreamError {
    code: Option<u16>,
    message: Option<String>,
    status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiCandidate {
    content: Option<GeminiCandidateContent>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiCandidateContent {
    #[serde(default)]
    parts: Vec<GeminiCandidatePart>,
}

#[derive(Deserialize)]
struct GeminiCandidatePart {
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiUsage {
    prompt_token_count: Option<u64>,
    candidates_token_count: Option<u64>,
}

fn map_gemini_stream_error(err: GeminiStreamError, api_key: &str) -> ProviderError {
    let message = redact_secret(
        err.message.as_deref().unwrap_or("Gemini streaming error"),
        api_key,
    );
    match err.code {
        Some(401 | 403) => ProviderError::Auth {
            status: err.code,
            message,
        },
        Some(429) => ProviderError::RateLimit {
            retry_after: None,
            message,
        },
        Some(500..=599) => ProviderError::Server {
            status: err.code,
            message,
        },
        Some(400..=499) => ProviderError::BadRequest {
            status: err.code,
            message,
        },
        _ => match err.status.as_deref() {
            Some("RESOURCE_EXHAUSTED") => ProviderError::RateLimit {
                retry_after: None,
                message,
            },
            Some("UNAUTHENTICATED" | "PERMISSION_DENIED") => ProviderError::Auth {
                status: err.code,
                message,
            },
            Some("INVALID_ARGUMENT") => ProviderError::BadRequest {
                status: err.code,
                message,
            },
            _ => ProviderError::Server {
                status: err.code,
                message,
            },
        },
    }
}

#[async_trait]
impl Provider for GeminiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo {
            id: self.model.clone(),
            label: self.model.clone(),
            supports_tools: true,
            supports_vision: true,
            context_length: 1_000_000,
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
                message: String::from("Gemini API key is required"),
            });
        }
        let base = if self.base_url.trim().is_empty() {
            "https://generativelanguage.googleapis.com/v1beta"
        } else {
            self.base_url.trim_end_matches('/')
        };

        let model_path = req.model_id.trim_start_matches("models/");
        let endpoint = format!("{base}/models/{model_path}:streamGenerateContent?alt=sse");

        let contents = req
            .messages
            .iter()
            .filter(|m| !matches!(m.role, Role::System))
            .map(|m| GeminiContent {
                role: match m.role {
                    Role::User => "user",
                    Role::Assistant => "model",
                    Role::System => "user",
                },
                parts: vec![GeminiPart {
                    text: m.content.as_str(),
                }],
            })
            .collect();

        let system_instruction = req
            .system_prompt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|sys| GeminiSystemInstruction {
                parts: vec![GeminiPart { text: sys }],
            });

        let generation_config = (req.temperature.is_some() || req.max_output_tokens.is_some()).then(
            || GeminiGenerationConfig {
                temperature: req.temperature,
                max_output_tokens: req.max_output_tokens,
            },
        );

        let payload = GeminiRequest {
            contents,
            system_instruction,
            generation_config,
        };

        let builder = self
            .client
            .post(&endpoint)
            .header("x-goog-api-key", self.api_key.trim())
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
            let mut latest_usage: Option<Usage> = None;
            let mut saw_finish = false;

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
                                    if let Ok(parsed) = serde_json::from_str::<GeminiChunk>(&sse_event.data) {
                                        if let Some(err) = parsed.error {
                                            let _ = tx.send(StreamEvent::Error(map_gemini_stream_error(err, &api_key))).await;
                                            return;
                                        }
                                        if let Some(usage) = parsed.usage_metadata {
                                            latest_usage = Some(Usage {
                                                input_tokens: usage.prompt_token_count.unwrap_or(0),
                                                output_tokens: usage.candidates_token_count.unwrap_or(0),
                                            });
                                        }
                                        for cand in parsed.candidates {
                                            if cand.finish_reason.is_some() {
                                                saw_finish = true;
                                            }
                                            if let Some(content) = cand.content {
                                                for part in content.parts {
                                                    if let Some(text) = part.text {
                                                        if !text.is_empty()
                                                            && tx.send(StreamEvent::Token(text)).await.is_err()
                                                        {
                                                            return;
                                                        }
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
                                    if let Ok(parsed) = serde_json::from_str::<GeminiChunk>(&sse_event.data) {
                                        if let Some(err) = parsed.error {
                                            let _ = tx.send(StreamEvent::Error(map_gemini_stream_error(err, &api_key))).await;
                                            return;
                                        }
                                        if let Some(usage) = parsed.usage_metadata {
                                            latest_usage = Some(Usage {
                                                input_tokens: usage.prompt_token_count.unwrap_or(0),
                                                output_tokens: usage.candidates_token_count.unwrap_or(0),
                                            });
                                        }
                                        for cand in parsed.candidates {
                                            if cand.finish_reason.is_some() {
                                                saw_finish = true;
                                            }
                                            if let Some(content) = cand.content {
                                                for part in content.parts {
                                                    if let Some(text) = part.text {
                                                        if !text.is_empty()
                                                            && tx.send(StreamEvent::Token(text)).await.is_err()
                                                        {
                                                            return;
                                                        }
                                                    }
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
