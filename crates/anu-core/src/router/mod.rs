//! Pure, I/O-free request routing and explicit fallback chain execution.
//!
//! - `route()` is a pure function mapping `(request_context, routing_config,
//!   available_providers)` to a primary `ModelRef` and an ordered fallback list.
//! - Fallback only triggers on `RateLimit`, `Network`, or `Server` errors that
//!   occur BEFORE the first token arrives.
//! - Never falls back on `Auth`, `BadRequest`, or `Cancelled`, and never switches
//!   models after streaming tokens have begun.

use crate::config::ModelRef;
use crate::providers::{ApiFormat, ChatRequest, Provider, ProviderError, StreamEvent, Usage};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    #[default]
    Manual,
    Rules,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleCondition {
    PromptLengthAbove { chars: usize },
    PromptContainsCodeFence,
    ConversationMessagesAbove { count: usize },
    Always,
}

impl RuleCondition {
    pub fn matches(&self, ctx: &RouteRequestContext<'_>) -> bool {
        match self {
            RuleCondition::PromptLengthAbove { chars } => ctx.prompt.chars().count() > *chars,
            RuleCondition::PromptContainsCodeFence => ctx.prompt.contains("```"),
            RuleCondition::ConversationMessagesAbove { count } => ctx.message_count > *count,
            RuleCondition::Always => true,
        }
    }

    pub fn summary(&self) -> String {
        match self {
            RuleCondition::PromptLengthAbove { chars } => format!("Prompt > {chars} chars"),
            RuleCondition::PromptContainsCodeFence => String::from("Prompt has ``` fence"),
            RuleCondition::ConversationMessagesAbove { count } => {
                format!("Messages > {count}")
            }
            RuleCondition::Always => String::from("Always"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingRule {
    pub condition: RuleCondition,
    pub target: ModelRef,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingConfig {
    #[serde(default)]
    pub mode: RoutingMode,
    #[serde(default)]
    pub rules: Vec<RoutingRule>,
    #[serde(default)]
    pub fallback_chain: Vec<ModelRef>,
}

#[derive(Debug, Clone)]
pub struct RouteRequestContext<'a> {
    pub prompt: &'a str,
    pub message_count: usize,
    pub selected_model: Option<&'a ModelRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableProvider {
    pub format: ApiFormat,
    pub has_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecision {
    pub primary: ModelRef,
    pub fallbacks: Vec<ModelRef>,
    pub matched_rule_index: Option<usize>,
}

fn provider_has_key(available: &[AvailableProvider], format: ApiFormat) -> bool {
    available
        .iter()
        .any(|p| p.format == format && p.has_key)
}

/// Pure routing function with zero I/O.
///
/// - In `Manual` mode, uses `ctx.selected_model`.
/// - In `Rules` mode, picks the first matching rule's target (or falls back to
///   `ctx.selected_model` if no rule matches).
/// - `fallbacks` comes strictly from `routing.fallback_chain`, preserving order,
///   deduplicating against `primary`, and skipping any provider without a stored key.
pub fn route(
    ctx: &RouteRequestContext<'_>,
    routing: &RoutingConfig,
    available: &[AvailableProvider],
) -> Option<RouteDecision> {
    let (primary, matched_rule_index) = match routing.mode {
        RoutingMode::Manual => (ctx.selected_model?.clone(), None),
        RoutingMode::Rules => {
            if let Some((idx, rule)) = routing
                .rules
                .iter()
                .enumerate()
                .find(|(_, r)| r.condition.matches(ctx))
            {
                (rule.target.clone(), Some(idx))
            } else {
                (ctx.selected_model?.clone(), None)
            }
        }
    };

    let mut fallbacks = Vec::new();
    for candidate in &routing.fallback_chain {
        if *candidate == primary || fallbacks.contains(candidate) {
            continue;
        }
        if !provider_has_key(available, candidate.provider) {
            continue;
        }
        fallbacks.push(candidate.clone());
    }

    Some(RouteDecision {
        primary,
        fallbacks,
        matched_rule_index,
    })
}

/// Returns true iff fallback is permitted for `err` given whether any token
/// has already been streamed to the user.
pub fn should_fallback(err: &ProviderError, received_first_token: bool) -> bool {
    if received_first_token {
        return false;
    }
    matches!(
        err,
        ProviderError::RateLimit { .. }
            | ProviderError::Network { .. }
            | ProviderError::Server { .. }
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutedStreamEvent {
    AttemptStarted {
        model: ModelRef,
        via_fallback: bool,
    },
    Token(String),
    Done {
        model: ModelRef,
        via_fallback: bool,
        usage: Option<Usage>,
    },
    Error {
        model: ModelRef,
        via_fallback: bool,
        error: ProviderError,
    },
}

/// Executes a `RouteDecision` across `primary` followed by explicitly configured
/// `fallbacks`, strictly enforcing `should_fallback` so errors after the first
/// token or non-retryable errors (`Auth`, `BadRequest`, `Cancelled`) never switch models.
pub fn stream_with_fallback<F>(
    decision: RouteDecision,
    req: ChatRequest,
    cancel_rx: watch::Receiver<bool>,
    build_provider: F,
) -> mpsc::Receiver<RoutedStreamEvent>
where
    F: Fn(&ModelRef) -> Option<Arc<dyn Provider>> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(64);

    tokio::spawn(async move {
        let mut attempts: Vec<(ModelRef, bool)> = Vec::with_capacity(1 + decision.fallbacks.len());
        attempts.push((decision.primary, false));
        for fb in decision.fallbacks {
            attempts.push((fb, true));
        }

        let last_idx = attempts.len() - 1;
        for (idx, (model_ref, via_fallback)) in attempts.into_iter().enumerate() {
            if *cancel_rx.borrow() {
                let _ = tx
                    .send(RoutedStreamEvent::Error {
                        model: model_ref,
                        via_fallback,
                        error: ProviderError::Cancelled,
                    })
                    .await;
                return;
            }

            let Some(provider) = build_provider(&model_ref) else {
                let err = ProviderError::Auth {
                    status: None,
                    message: format!("No key for {}", model_ref.provider.slug()),
                };
                if idx == last_idx || !should_fallback(&err, false) {
                    let _ = tx
                        .send(RoutedStreamEvent::Error {
                            model: model_ref,
                            via_fallback,
                            error: err,
                        })
                        .await;
                    return;
                }
                continue;
            };

            if tx
                .send(RoutedStreamEvent::AttemptStarted {
                    model: model_ref.clone(),
                    via_fallback,
                })
                .await
                .is_err()
            {
                return;
            }

            let mut attempt_req = req.clone();
            attempt_req.model_id = model_ref.model_id.clone();

            let mut received_first_token = false;
            match provider.stream(attempt_req, cancel_rx.clone()).await {
                Ok(mut inner_rx) => {
                    let mut fallback_next = false;
                    while let Some(ev) = inner_rx.recv().await {
                        match ev {
                            StreamEvent::Token(tok) => {
                                received_first_token = true;
                                if tx.send(RoutedStreamEvent::Token(tok)).await.is_err() {
                                    return;
                                }
                            }
                            StreamEvent::Done { usage } => {
                                let _ = tx
                                    .send(RoutedStreamEvent::Done {
                                        model: model_ref,
                                        via_fallback,
                                        usage,
                                    })
                                    .await;
                                return;
                            }
                            StreamEvent::Error(error) => {
                                if idx < last_idx && should_fallback(&error, received_first_token) {
                                    fallback_next = true;
                                    break;
                                }
                                let _ = tx
                                    .send(RoutedStreamEvent::Error {
                                        model: model_ref,
                                        via_fallback,
                                        error,
                                    })
                                    .await;
                                return;
                            }
                        }
                    }
                    if !fallback_next {
                        return;
                    }
                }
                Err(error) => {
                    if idx < last_idx && should_fallback(&error, false) {
                        continue;
                    }
                    let _ = tx
                        .send(RoutedStreamEvent::Error {
                            model: model_ref,
                            via_fallback,
                            error,
                        })
                        .await;
                    return;
                }
            }
        }
    });

    rx
}

#[cfg(test)]
mod tests {
    use super::{
        AvailableProvider, RouteRequestContext, RoutingConfig, RoutingMode, RoutingRule,
        RuleCondition, route, should_fallback,
    };
    use crate::config::ModelRef;
    use crate::providers::{ApiFormat, ProviderError};

    fn mref(provider: ApiFormat, model_id: &str) -> ModelRef {
        ModelRef {
            provider,
            model_id: model_id.to_owned(),
        }
    }

    fn all_keyed() -> Vec<AvailableProvider> {
        vec![
            AvailableProvider {
                format: ApiFormat::OpenAiCompatible,
                has_key: true,
            },
            AvailableProvider {
                format: ApiFormat::Gemini,
                has_key: true,
            },
            AvailableProvider {
                format: ApiFormat::Anthropic,
                has_key: true,
            },
        ]
    }

    #[test]
    fn manual_mode_uses_selected_model_and_filters_fallback_chain() {
        let selected = mref(ApiFormat::OpenAiCompatible, "primary-model");
        let routing = RoutingConfig {
            mode: RoutingMode::Manual,
            rules: vec![RoutingRule {
                condition: RuleCondition::Always,
                target: mref(ApiFormat::Anthropic, "should-ignore-in-manual"),
            }],
            fallback_chain: vec![
                selected.clone(),
                mref(ApiFormat::Gemini, "gemini-fb"),
                mref(ApiFormat::Anthropic, "anthropic-fb"),
            ],
        };
        let available = vec![
            AvailableProvider {
                format: ApiFormat::OpenAiCompatible,
                has_key: true,
            },
            AvailableProvider {
                format: ApiFormat::Gemini,
                has_key: false, // must be skipped!
            },
            AvailableProvider {
                format: ApiFormat::Anthropic,
                has_key: true,
            },
        ];

        let decision = route(
            &RouteRequestContext {
                prompt: "hello",
                message_count: 1,
                selected_model: Some(&selected),
            },
            &routing,
            &available,
        )
        .expect("decision");

        assert_eq!(decision.primary, selected);
        assert_eq!(decision.matched_rule_index, None);
        // Only Anthropic (keyed, in chain, not duplicate of primary) remains.
        assert_eq!(
            decision.fallbacks,
            vec![mref(ApiFormat::Anthropic, "anthropic-fb")]
        );
    }

    #[test]
    fn rules_mode_evaluates_all_conditions_and_first_match_wins() {
        let default_model = mref(ApiFormat::OpenAiCompatible, "default");
        let code_model = mref(ApiFormat::Anthropic, "coder");
        let long_model = mref(ApiFormat::Gemini, "long-ctx");
        let many_msgs_model = mref(ApiFormat::OpenAiCompatible, "thread");
        let always_model = mref(ApiFormat::Gemini, "catch-all");

        let routing = RoutingConfig {
            mode: RoutingMode::Rules,
            rules: vec![
                RoutingRule {
                    condition: RuleCondition::PromptContainsCodeFence,
                    target: code_model.clone(),
                },
                RoutingRule {
                    condition: RuleCondition::PromptLengthAbove { chars: 20 },
                    target: long_model.clone(),
                },
                RoutingRule {
                    condition: RuleCondition::ConversationMessagesAbove { count: 4 },
                    target: many_msgs_model.clone(),
                },
                RoutingRule {
                    condition: RuleCondition::Always,
                    target: always_model.clone(),
                },
            ],
            fallback_chain: vec![],
        };
        let available = all_keyed();

        // Matches BOTH code fence AND prompt length > 20 -> first match wins!
        let d_code = route(
            &RouteRequestContext {
                prompt: "Fix this:\n```rust\nfn main() {}\n```",
                message_count: 1,
                selected_model: Some(&default_model),
            },
            &routing,
            &available,
        )
        .unwrap();
        assert_eq!(d_code.primary, code_model);
        assert_eq!(d_code.matched_rule_index, Some(0));

        // Length > 20
        let d_long = route(
            &RouteRequestContext {
                prompt: "This prompt definitely has more than twenty characters.",
                message_count: 1,
                selected_model: Some(&default_model),
            },
            &routing,
            &available,
        )
        .unwrap();
        assert_eq!(d_long.primary, long_model);
        assert_eq!(d_long.matched_rule_index, Some(1));

        // Messages > 4
        let d_msgs = route(
            &RouteRequestContext {
                prompt: "hi",
                message_count: 5,
                selected_model: Some(&default_model),
            },
            &routing,
            &available,
        )
        .unwrap();
        assert_eq!(d_msgs.primary, many_msgs_model);
        assert_eq!(d_msgs.matched_rule_index, Some(2));

        // Catch-all Always
        let d_always = route(
            &RouteRequestContext {
                prompt: "hi",
                message_count: 1,
                selected_model: Some(&default_model),
            },
            &routing,
            &available,
        )
        .unwrap();
        assert_eq!(d_always.primary, always_model);
        assert_eq!(d_always.matched_rule_index, Some(3));
        assert!(d_always.fallbacks.is_empty());
    }

    #[test]
    fn fallback_never_selects_provider_outside_user_chain() {
        let primary = mref(ApiFormat::OpenAiCompatible, "only-primary");
        let routing = RoutingConfig {
            mode: RoutingMode::Manual,
            rules: vec![],
            fallback_chain: vec![],
        };
        let decision = route(
            &RouteRequestContext {
                prompt: "hello",
                message_count: 1,
                selected_model: Some(&primary),
            },
            &routing,
            &all_keyed(),
        )
        .unwrap();

        assert_eq!(decision.primary, primary);
        assert!(decision.fallbacks.is_empty());
    }

    #[test]
    fn fallback_policy_allows_only_retryable_errors_before_first_token() {
        let rate = ProviderError::RateLimit {
            retry_after: Some(2),
            message: "429".into(),
        };
        let net = ProviderError::Network {
            message: "reset".into(),
        };
        let server = ProviderError::Server {
            status: Some(503),
            message: "down".into(),
        };
        let auth = ProviderError::Auth {
            status: Some(401),
            message: "bad key".into(),
        };
        let bad = ProviderError::BadRequest {
            status: Some(400),
            message: "bad".into(),
        };
        let cancel = ProviderError::Cancelled;

        assert!(should_fallback(&rate, false));
        assert!(should_fallback(&net, false));
        assert!(should_fallback(&server, false));
        assert!(!should_fallback(&auth, false));
        assert!(!should_fallback(&bad, false));
        assert!(!should_fallback(&cancel, false));

        // After first token: NEVER fall back on any error.
        assert!(!should_fallback(&rate, true));
        assert!(!should_fallback(&net, true));
        assert!(!should_fallback(&server, true));
        assert!(!should_fallback(&auth, true));
    }
}
