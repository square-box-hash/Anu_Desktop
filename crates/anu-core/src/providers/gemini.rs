//! Direct Google Gemini REST API SSE streaming provider.

use super::sse::SseParser;
use super::{ChatRequest, ModelInfo, Provider, ProviderError, Role, StreamEvent, Usage};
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
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiCandidateContent>,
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
            return Err(ProviderError::Config("Gemini API key is required".into()));
        }
        let base = if self.base_url.trim().is_empty() {
            "https://generativelanguage.googleapis.com/v1beta"
        } else {
            self.base_url.trim_end_matches('/')
        };

        let model_path = req.model.trim_start_matches("models/");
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

        let system_instruction = req.system_prompt.as_deref().filter(|s| !s.trim().is_empty()).map(
            |sys| GeminiSystemInstruction {
                parts: vec![GeminiPart { text: sys }],
            },
        );

        let payload = GeminiRequest {
            contents,
            system_instruction,
        };

        let response = self
            .client
            .post(&endpoint)
            .header("x-goog-api-key", self.api_key.trim())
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
                                    if let Ok(parsed) = serde_json::from_str::<GeminiChunk>(&raw) {
                                        if let Some(usage) = parsed.usage_metadata {
                                            let _ = tx.send(StreamEvent::Usage(Usage {
                                                input_tokens: usage.prompt_token_count.unwrap_or(0),
                                                output_tokens: usage.candidates_token_count.unwrap_or(0),
                                            })).await;
                                        }
                                        for cand in parsed.candidates {
                                            if let Some(content) = cand.content {
                                                for part in content.parts {
                                                    if let Some(text) = part.text {
                                                        if !text.is_empty() && tx.send(StreamEvent::Token(text)).await.is_err() {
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
