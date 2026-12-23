//! Offline mock HTTP server tests for all three provider adapters and fallback execution.
//! Zero external network access: binds strictly to `127.0.0.1:0`.

use anu_core::config::ModelRef;
use anu_core::providers::{
    ApiFormat, ChatMessage, ChatRequest, ProviderError, Role, StreamEvent, build_provider,
};
use anu_core::router::{RouteDecision, RoutedStreamEvent, stream_with_fallback};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

struct MockServer {
    base_url: String,
    last_request: Arc<Mutex<String>>,
}

async fn spawn_mock_http<F, Fut>(handler: F) -> MockServer
where
    F: Fn(String, tokio::net::TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let last_request = Arc::new(Mutex::new(String::new()));
    let last_clone = Arc::clone(&last_request);
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let last = Arc::clone(&last_clone);
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let mut req = String::new();
                loop {
                    match socket.read(&mut buf).await {
                        Ok(0) => break,
                        Ok(n) => {
                            req.push_str(&String::from_utf8_lossy(&buf[..n]));
                            if let Some(header_end) = req.find("\r\n\r\n") {
                                let headers = &req[..header_end];
                                let content_len = headers
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())
                                            .flatten()
                                    })
                                    .unwrap_or(0);
                                let body_len = req.len() - (header_end + 4);
                                if body_len >= content_len {
                                    break;
                                }
                            }
                        }
                        Err(_) => return,
                    }
                }
                *last.lock().unwrap() = req.clone();
                h(req, socket).await;
            });
        }
    });

    MockServer {
        base_url: format!("http://127.0.0.1:{}", addr.port()),
        last_request,
    }
}

fn sample_request(model_id: &str) -> ChatRequest {
    ChatRequest {
        model_id: model_id.to_owned(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: String::from("Say hi"),
        }],
        system_prompt: Some(String::from("Be brief.")),
        temperature: Some(0.2),
        max_output_tokens: Some(128),
    }
}

async fn write_sse(socket: &mut tokio::net::TcpStream, chunks: &[&[u8]]) {
    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
    let _ = socket.write_all(hdr.as_bytes()).await;
    for chunk in chunks {
        let _ = socket.write_all(chunk).await;
        let _ = socket.flush().await;
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn openai_adapter_normal_multiline_usage_and_headers() {
    let server = spawn_mock_http(|_req, mut sock| async move {
        write_sse(
            &mut sock,
            &[
                b"data: {\"choices\":[{\"delta\":{\"content\":\"Hel",
                b"lo\"}}]}\n\n",
                // Multi-line JSON split across two SSE data: lines
                b"data: {\"choices\":[{\"delta\":\ndata: {\"content\":\" world\"},\"finish_reason\":\"stop\"}]}\n\n",
                b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\n",
                b"data: [DONE]\n\n",
            ],
        )
        .await;
    })
    .await;

    let provider = build_provider(
        "oai".into(),
        ApiFormat::OpenAiCompatible,
        format!("{}/v1", server.base_url),
        "sk-oai-test-key".into(),
        "gpt-test".into(),
    );
    let (_tx, rx) = watch::channel(false);
    let mut stream = provider
        .stream(sample_request("gpt-test"), rx)
        .await
        .expect("stream");

    let mut text = String::new();
    let mut done_usage = None;
    while let Some(ev) = stream.recv().await {
        match ev {
            StreamEvent::Token(t) => text.push_str(&t),
            StreamEvent::Done { usage } => {
                done_usage = usage;
                break;
            }
            StreamEvent::Error(e) => panic!("unexpected error: {e}"),
        }
    }

    assert_eq!(text, "Hello world");
    let usage = done_usage.expect("expected usage");
    assert_eq!(usage.input_tokens, 5);
    assert_eq!(usage.output_tokens, 2);

    let req = server.last_request.lock().unwrap().clone();
    assert!(req.starts_with("POST /v1/chat/completions "));
    assert!(req.to_lowercase().contains("authorization: bearer sk-oai-test-key"));
    assert!(req.contains("\"include_usage\":true"));
}

#[tokio::test]
async fn gemini_adapter_uses_header_not_url_and_parses_sse() {
    let key = "AIza-secret-gemini-key-42";
    let server = spawn_mock_http(|_req, mut sock| async move {
        write_sse(
            &mut sock,
            &[
                b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hi \"}]}}]}\n\n",
                b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\ndata: \"Gemini\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":2}}\n\n",
            ],
        )
        .await;
    })
    .await;

    let provider = build_provider(
        "gem".into(),
        ApiFormat::Gemini,
        format!("{}/v1beta", server.base_url),
        key.into(),
        "gemini-2.5-flash".into(),
    );
    let (_tx, rx) = watch::channel(false);
    let mut stream = provider
        .stream(sample_request("gemini-2.5-flash"), rx)
        .await
        .expect("stream");

    let mut text = String::new();
    let mut usage_out = None;
    while let Some(ev) = stream.recv().await {
        match ev {
            StreamEvent::Token(t) => text.push_str(&t),
            StreamEvent::Done { usage } => usage_out = usage,
            StreamEvent::Error(e) => panic!("unexpected error: {e}"),
        }
    }

    assert_eq!(text, "Hi Gemini");
    assert_eq!(usage_out.unwrap().input_tokens, 4);
    assert_eq!(usage_out.unwrap().output_tokens, 2);

    let req = server.last_request.lock().unwrap().clone();
    let first_line = req.lines().next().unwrap();
    assert!(first_line.contains(":streamGenerateContent?alt=sse"));
    assert!(!first_line.contains(key), "API key must NEVER be in URL");
    assert!(req.to_lowercase().contains(&format!("x-goog-api-key: {}", key.to_lowercase())));
}

#[tokio::test]
async fn anthropic_adapter_sends_version_and_max_tokens_and_merges_usage() {
    let key = "sk-ant-test-key-77";
    let server = spawn_mock_http(|_req, mut sock| async move {
        write_sse(
            &mut sock,
            &[
                b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":11,\"output_tokens\":0}}}\n\n",
                b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\ndata: \"delta\":{\"type\":\"text_delta\",\"text\":\"Anthropic \"}}\n\n",
                b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"OK\"}}\n\n",
                b"event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}\n\n",
                b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
            ],
        )
        .await;
    })
    .await;

    let provider = build_provider(
        "ant".into(),
        ApiFormat::Anthropic,
        server.base_url.clone(),
        key.into(),
        "claude-sonnet-4-20250514".into(),
    );
    let (_tx, rx) = watch::channel(false);
    let mut stream = provider
        .stream(sample_request("claude-sonnet-4-20250514"), rx)
        .await
        .expect("stream");

    let mut text = String::new();
    let mut usage_out = None;
    while let Some(ev) = stream.recv().await {
        match ev {
            StreamEvent::Token(t) => text.push_str(&t),
            StreamEvent::Done { usage } => usage_out = usage,
            StreamEvent::Error(e) => panic!("unexpected error: {e}"),
        }
    }

    assert_eq!(text, "Anthropic OK");
    assert_eq!(usage_out.unwrap().input_tokens, 11);
    assert_eq!(usage_out.unwrap().output_tokens, 7);

    let req = server.last_request.lock().unwrap().clone();
    assert!(req.starts_with("POST /v1/messages "));
    assert!(req.to_lowercase().contains("anthropic-version: 2023-06-01"));
    assert!(req.to_lowercase().contains(&format!("x-api-key: {}", key.to_lowercase())));
    assert!(req.contains("\"max_tokens\":128"));
}

#[tokio::test]
async fn adapters_map_http_error_bodies_and_midstream_disconnect_and_cancel() {
    let secret = "sk-do-not-leak-me-12345";

    // 401 Auth with secret echoed in body
    let err_server = spawn_mock_http(move |_req, mut sock| async move {
        let body = format!("{{\"error\":{{\"message\":\"bad key {secret}\"}}}}");
        let resp = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    })
    .await;

    for format in ApiFormat::ALL {
        let p = build_provider(
            format.slug().into(),
            format,
            err_server.base_url.clone(),
            secret.into(),
            "m".into(),
        );
        let (_tx, rx) = watch::channel(false);
        let err = match p.stream(sample_request("m"), rx).await {
            Ok(_) => panic!("expected Auth error for {format}"),
            Err(e) => e,
        };
        assert!(matches!(err, ProviderError::Auth { status: Some(401), .. }));
        assert!(!err.to_string().contains(secret));
    }

    // Mid-stream disconnect without terminator for all 3 adapters
    let disc_openai = spawn_mock_http(|_req, mut sock| async move {
        write_sse(&mut sock, &[b"data: {\"choices\":[{\"delta\":{\"content\":\"part\"}}]}\n\n"]).await;
    })
    .await;
    let disc_gemini = spawn_mock_http(|_req, mut sock| async move {
        write_sse(&mut sock, &[b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"part\"}]}}]}\n\n"]).await;
    })
    .await;
    let disc_anthropic = spawn_mock_http(|_req, mut sock| async move {
        write_sse(&mut sock, &[b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"part\"}}\n\n"]).await;
    })
    .await;

    for (fmt, url) in [
        (ApiFormat::OpenAiCompatible, disc_openai.base_url),
        (ApiFormat::Gemini, disc_gemini.base_url),
        (ApiFormat::Anthropic, disc_anthropic.base_url),
    ] {
        let p = build_provider(fmt.slug().into(), fmt, url, "key".into(), "m".into());
        let (_tx, rx) = watch::channel(false);
        let mut s = p.stream(sample_request("m"), rx).await.unwrap();
        let mut saw_err = false;
        while let Some(ev) = s.recv().await {
            if let StreamEvent::Error(e) = ev {
                assert!(matches!(e, ProviderError::Network { .. }), "got {e:?} for {fmt}");
                saw_err = true;
            }
        }
        assert!(saw_err, "expected disconnect error for {fmt}");
    }

    // Slow stream cancellation via cancel_rx
    let slow_server = spawn_mock_http(|_req, mut sock| async move {
        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        let _ = sock.write_all(hdr.as_bytes()).await;
        let _ = sock.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"one\"}}]}\n\n").await;
        let _ = sock.flush().await;
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    })
    .await;

    let p = build_provider(
        "slow".into(),
        ApiFormat::OpenAiCompatible,
        slow_server.base_url,
        "key".into(),
        "m".into(),
    );
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let mut s = p.stream(sample_request("m"), cancel_rx).await.unwrap();
    assert_eq!(s.recv().await, Some(StreamEvent::Token("one".into())));
    cancel_tx.send(true).unwrap();
    assert_eq!(s.recv().await, Some(StreamEvent::Error(ProviderError::Cancelled)));
}

#[tokio::test]
async fn fallback_triggers_only_before_first_token_and_only_for_allowed_errors() {
    let server_500 = spawn_mock_http(|_req, mut sock| async move {
        let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\nboom";
        let _ = sock.write_all(resp.as_bytes()).await;
    })
    .await;
    let server_ok = spawn_mock_http(|_req, mut sock| async move {
        write_sse(
            &mut sock,
            &[
                b"data: {\"choices\":[{\"delta\":{\"content\":\"from-fb\"},\"finish_reason\":\"stop\"}]}\n\n",
                b"data: [DONE]\n\n",
            ],
        )
        .await;
    })
    .await;
    let server_mid_fail = spawn_mock_http(|_req, mut sock| async move {
        write_sse(
            &mut sock,
            &[
                b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
                // EOF mid-stream -> Network error AFTER first token
            ],
        )
        .await;
    })
    .await;

    // 1) Primary returns 500 before any token -> falls back successfully.
    let decision = RouteDecision {
        primary: ModelRef {
            provider: ApiFormat::OpenAiCompatible,
            model_id: "primary".into(),
        },
        fallbacks: vec![ModelRef {
            provider: ApiFormat::OpenAiCompatible,
            model_id: "backup".into(),
        }],
        matched_rule_index: None,
    };
    let u1 = server_500.base_url.clone();
    let u2 = server_ok.base_url.clone();
    let (_tx, rx) = watch::channel(false);
    let mut routed = stream_with_fallback(decision.clone(), sample_request("primary"), rx, move |m| {
        let url = if m.model_id == "primary" { u1.clone() } else { u2.clone() };
        Some(build_provider(m.model_id.clone(), m.provider, url, "k".into(), m.model_id.clone()))
    });

    let mut tokens = String::new();
    let mut finished_via_fb = false;
    while let Some(ev) = routed.recv().await {
        match ev {
            RoutedStreamEvent::Token(t) => tokens.push_str(&t),
            RoutedStreamEvent::Done { model, via_fallback, .. } => {
                assert_eq!(model.model_id, "backup");
                assert!(via_fallback);
                finished_via_fb = true;
            }
            RoutedStreamEvent::Error { error, .. } => panic!("should have fallen back: {error}"),
            RoutedStreamEvent::AttemptStarted { .. } => {}
        }
    }
    assert_eq!(tokens, "from-fb");
    assert!(finished_via_fb);

    // 2) Primary fails mid-stream AFTER first token -> MUST NOT fall back!
    let u_mid = server_mid_fail.base_url.clone();
    let u_ok = server_ok.base_url.clone();
    let (_tx, rx) = watch::channel(false);
    let mut routed_mid = stream_with_fallback(decision, sample_request("primary"), rx, move |m| {
        let url = if m.model_id == "primary" { u_mid.clone() } else { u_ok.clone() };
        Some(build_provider(m.model_id.clone(), m.provider, url, "k".into(), m.model_id.clone()))
    });

    let mut mid_tokens = String::new();
    let mut saw_primary_err = false;
    while let Some(ev) = routed_mid.recv().await {
        match ev {
            RoutedStreamEvent::Token(t) => mid_tokens.push_str(&t),
            RoutedStreamEvent::Done { .. } => panic!("must not switch to fallback after token"),
            RoutedStreamEvent::Error { model, via_fallback, .. } => {
                assert_eq!(model.model_id, "primary");
                assert!(!via_fallback);
                saw_primary_err = true;
            }
            RoutedStreamEvent::AttemptStarted { model, .. } => {
                assert_eq!(model.model_id, "primary", "must never start fallback after token");
            }
        }
    }
    assert_eq!(mid_tokens, "partial");
    assert!(saw_primary_err);
}

#[tokio::test]
async fn network_failure_maps_to_network_error_without_leaking_key() {
    let secret = "sk-net-secret-55555";
    // Port 1 on loopback refuses connections immediately.
    let p = build_provider(
        "dead".into(),
        ApiFormat::OpenAiCompatible,
        "http://127.0.0.1:1".into(),
        secret.into(),
        "m".into(),
    );
    let (_tx, rx) = watch::channel(false);
    let err = match p.stream(sample_request("m"), rx).await {
        Ok(_) => panic!("expected network error"),
        Err(e) => e,
    };
    assert!(matches!(err, ProviderError::Network { .. }));
    assert!(!err.to_string().contains(secret));
}
