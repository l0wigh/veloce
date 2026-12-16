//! Both adapters against a fake local SSE server.

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use veloce_proto::{ContentPart, Effort, Message, Reasoning, Role, Usage};
use veloce_providers::{
    Anthropic, Chunk, Gemini, OpenAiCompat, OpencodeZen, Provider, ProviderError, Request, ToolDef,
};

/// Serves a single request; returns the URL and the received request (headers, body).
async fn serve(status: &str, body: String) -> (String, tokio::task::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    );
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        let (headers, request) = loop {
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            data.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&data).into_owned();
            if let Some((headers, rest)) = text.split_once("\r\n\r\n")
                && let Ok(json) = serde_json::from_str::<Value>(rest)
            {
                break (headers.to_lowercase(), json);
            }
            assert!(n > 0, "incomplete request");
        };
        socket.write_all((head + &body).as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
        (headers, request)
    });
    (url, task)
}

fn request() -> Request {
    Request {
        model: "m".into(),
        system: "sys".into(),
        messages: vec![Message::text(Role::User, "hi")],
        max_tokens: None,
        tools: Vec::new(),
        session: None,
        reasoning: None,
    }
}

async fn collect(provider: &dyn Provider) -> Vec<Result<Chunk, ProviderError>> {
    provider.stream(request()).collect().await
}

/// Session header that `OpencodeZen` sends for `model` when the request has `session`.
async fn session_header(model: &str, session: Option<&str>) -> String {
    let (url, server) = serve("200 OK", String::new()).await;
    let provider = OpencodeZen::new(&format!("{url}/v1"), "secret".into())
        .unwrap()
        .with_session_header("x-opencode-session".into());
    let mut request = request();
    request.model = model.into();
    request.session = session.map(str::to_owned);
    let _ = provider.stream(request).collect::<Vec<_>>().await;
    let (headers, _) = server.await.unwrap();
    headers
        .lines()
        .find_map(|line| line.strip_prefix("x-opencode-session: "))
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn zen_sends_the_session_of_each_conversation_on_every_route() {
    // `gpt-` goes to /responses, `claude-` to /messages, the others to /chat/completions.
    for model in ["m", "gpt-5", "claude-haiku"] {
        assert_eq!(
            session_header(model, Some("conv-a")).await,
            "conv-a",
            "{model}"
        );
        assert_eq!(
            session_header(model, Some("conv-b")).await,
            "conv-b",
            "{model}"
        );
        // Without a session, the identifier of the process is kept.
        let fallback = session_header(model, None).await;
        assert!(fallback.starts_with("veloce-"), "{model}: {fallback}");
    }
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|e| format!("data: {e}\n\n")).collect()
}

#[tokio::test]
async fn openai_streams_text_and_usage() {
    let body = sse(&[
        json!({"choices": [{"delta": {"content": "Hel"}}]}),
        json!({"choices": [{"delta": {"content": "lo ✓"}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 12, "completion_tokens": 3,
               "prompt_tokens_details": {"cached_tokens": 8}}}),
    ]) + "data: [DONE]\n\n";
    let (url, server) = serve("200 OK", body).await;
    let provider = OpenAiCompat::new(&url, Some("secret".into()))
        .unwrap()
        .with_session_header("x-opencode-session".into());

    let chunks: Vec<Chunk> = collect(&provider)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let (headers, sent) = server.await.unwrap();

    assert!(headers.starts_with("post /chat/completions"));
    assert!(headers.contains("authorization: bearer secret"));
    assert!(headers.contains("x-opencode-session: veloce-"));
    assert!(headers.contains(concat!("user-agent: veloce/", env!("CARGO_PKG_VERSION"))));
    assert_eq!(
        sent["messages"][0],
        json!({"role": "system", "content": "sys"})
    );
    assert_eq!(chunks[0], Chunk::Text("Hel".into()));
    assert_eq!(chunks[1], Chunk::Text("lo ✓".into()));
    let usage = Usage {
        input_tokens: 12,
        output_tokens: 3,
        cache_read_tokens: 8,
        cache_write_tokens: 0,
    };
    assert_eq!(
        chunks[2],
        Chunk::Done {
            usage,
            stop_reason: Some("stop".into())
        }
    );
}

#[tokio::test]
async fn anthropic_streams_text_usage_and_marks_cache() {
    let body = sse(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 4,
               "cache_read_input_tokens": 10, "cache_creation_input_tokens": 2}}}),
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hi"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"},
               "usage": {"output_tokens": 5}}),
        json!({"type": "message_stop"}),
    ]);
    let (url, server) = serve("200 OK", body).await;
    let provider = Anthropic::new(&url, "secret".into()).unwrap();

    let chunks: Vec<Chunk> = collect(&provider)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let (headers, sent) = server.await.unwrap();

    assert!(headers.starts_with("post /v1/messages"));
    assert!(headers.contains("x-api-key: secret"));
    assert_eq!(sent["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(
        sent["messages"][0]["content"][0]["cache_control"]["type"],
        "ephemeral"
    );
    assert_eq!(chunks[0], Chunk::Text("Hi".into()));
    let usage = Usage {
        input_tokens: 16,
        output_tokens: 5,
        cache_read_tokens: 10,
        cache_write_tokens: 2,
    };
    assert_eq!(
        chunks[1],
        Chunk::Done {
            usage,
            stop_reason: Some("end_turn".into())
        }
    );
}

#[tokio::test]
async fn truncated_stream_is_an_error() {
    let body = sse(&[json!({"choices": [{"delta": {"content": "Hel"}}]})]);
    let (url, _server) = serve("200 OK", body).await;
    let chunks = collect(&OpenAiCompat::new(&url, None).unwrap()).await;
    assert!(matches!(chunks.last(), Some(Err(ProviderError::Truncated))));
}

#[tokio::test]
async fn http_error_is_reported() {
    let (url, _server) = serve("401 Unauthorized", "bad key".into()).await;
    let chunks = collect(&Anthropic::new(&url, "x".into()).unwrap()).await;
    assert!(matches!(
        &chunks[..],
        [Err(ProviderError::Status { status: 401, .. })]
    ));
}

#[tokio::test]
async fn openai_assembles_tool_calls() {
    let body = sse(&[
        json!({"choices": [{"delta": {"reasoning_content": "hm"}}]}),
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
               "function": {"name": "read", "arguments": "{\"pa"}}]}}]}),
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0,
               "function": {"arguments": "th\":\"a\"}"}}]}, "finish_reason": "tool_calls"}]}),
    ]);
    let (url, _server) = serve("200 OK", body).await;
    let chunks: Vec<Chunk> = collect(&OpenAiCompat::new(&url, None).unwrap())
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(chunks[0], Chunk::ReasoningDelta("hm".into()));
    assert!(matches!(&chunks[1], Chunk::Reasoning(r) if r.text == "hm"));
    assert!(matches!(&chunks[2], Chunk::ToolCall(c)
        if c.id == "c1" && c.name == "read" && c.arguments == json!({"path": "a"})));
}

#[tokio::test]
async fn anthropic_assembles_tool_calls() {
    let body = sse(&[
        json!({"type": "content_block_start", "content_block": {"type": "tool_use", "id": "t1", "name": "read"}}),
        json!({"type": "content_block_delta", "delta": {"type": "input_json_delta", "partial_json": "{\"path\":\"a\"}"}}),
        json!({"type": "content_block_stop"}),
        json!({"type": "message_stop"}),
    ]);
    let (url, _server) = serve("200 OK", body).await;
    let chunks = collect(&Anthropic::new(&url, "x".into()).unwrap()).await;
    assert!(matches!(&chunks[0], Ok(Chunk::ToolCall(c))
        if c.id == "t1" && c.arguments == json!({"path": "a"})));
}

#[tokio::test]
async fn gemini_streams_calls_and_echoes_the_signature() {
    let body = sse(&[
        json!({"candidates": [{"content": {"parts": [
            {"functionCall": {"name": "read", "args": {"path": "a"}}, "thoughtSignature": "s1"}]}}]}),
        json!({"candidates": [{"finishReason": "STOP"}],
               "usageMetadata": {"promptTokenCount": 9, "candidatesTokenCount": 2, "thoughtsTokenCount": 3}}),
    ]);
    let (url, _server) = serve("200 OK", body).await;
    let provider = Gemini::new(&url, "k".into()).unwrap();
    let chunks: Vec<Chunk> = collect(&provider)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let (Chunk::Reasoning(signature), Chunk::ToolCall(call)) = (&chunks[0], &chunks[1]) else {
        panic!("{chunks:?}");
    };
    assert!(matches!(&chunks[2], Chunk::Done { usage, .. } if usage.output_tokens == 5));

    let (url, server) = serve(
        "200 OK",
        sse(&[json!({"candidates": [{"finishReason": "STOP"}]})]),
    )
    .await;
    let mut next = request();
    next.messages.push(Message {
        role: Role::Assistant,
        content: vec![
            ContentPart::Reasoning(signature.clone()),
            ContentPart::ToolCall(call.clone()),
        ],
    });
    next.messages.push(Message {
        role: Role::Tool,
        content: vec![ContentPart::ToolResult {
            call_id: call.id.clone(),
            content: "ok".into(),
            is_error: false,
        }],
    });
    let _: Vec<_> = Gemini::new(&url, "k".into())
        .unwrap()
        .stream(next)
        .collect()
        .await;
    let (headers, sent) = server.await.unwrap();
    assert!(headers.starts_with("post /models/m:streamgeneratecontent?alt=sse"));
    assert!(headers.contains("x-goog-api-key: k"));
    assert_eq!(sent["contents"][1]["parts"][0]["thoughtSignature"], "s1");
    assert_eq!(
        sent["contents"][2]["parts"][0]["functionResponse"]["name"],
        "read"
    );
}

/// A 429 then a 200: the request is replayed, without reporting anything.
#[tokio::test]
async fn transient_errors_are_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let done =
            sse(&[json!({"choices": [{"delta": {"content": "ok"}, "finish_reason": "stop"}]})]);
        for reply in [
            "HTTP/1.1 429 Too Many Requests\r\nretry-after: 0\r\nconnection: close\r\n\r\n"
                .to_owned(),
            format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{done}"),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 8192];
            let _ = socket.read(&mut buf).await.unwrap();
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    let chunks = collect(&OpenAiCompat::new(&url, None).unwrap()).await;
    assert!(matches!(&chunks[0], Ok(Chunk::Text(t)) if t == "ok"));
}

/// One turn through `opencode`: returns what was sent, after checking the
/// headers and that the answer is a text, a tool call and the usage.
async fn zen_turn(model: &str, path: &str, auth: &str, events: &[Value], usage: Usage) -> Value {
    let (url, server) = serve("200 OK", sse(events)).await;
    let provider = OpencodeZen::new(&format!("{url}/v1"), "secret".into())
        .unwrap()
        .with_session_header("x-opencode-session".into());
    let mut request = request();
    request.model = model.into();
    request.tools = vec![ToolDef {
        name: "read".into(),
        description: "d".into(),
        schema: json!({"type": "object"}),
    }];
    request.messages.push(Message {
        role: Role::Assistant,
        content: vec![ContentPart::ToolCall(veloce_proto::ToolCall {
            id: "c0".into(),
            name: "read".into(),
            arguments: json!({}),
        })],
    });
    request.messages.push(Message {
        role: Role::Tool,
        content: vec![ContentPart::ToolResult {
            call_id: "c0".into(),
            content: "ok".into(),
            is_error: false,
        }],
    });

    let chunks: Vec<Chunk> = provider.stream(request).map(Result::unwrap).collect().await;
    let (headers, sent) = server.await.unwrap();

    assert!(headers.starts_with(&format!("post {path} ")), "{headers}");
    assert!(headers.contains(auth), "{headers}");
    assert!(headers.contains("x-opencode-session: veloce-"));
    assert!(headers.contains(concat!("user-agent: veloce/", env!("CARGO_PKG_VERSION"))));
    assert_eq!(chunks[0], Chunk::Text("Hi".into()));
    assert!(matches!(&chunks[1], Chunk::ToolCall(c)
        if c.id == "c1" && c.name == "read" && c.arguments == json!({"path": "a"})));
    assert!(matches!(&chunks[2], Chunk::Done { usage: u, .. } if *u == usage));
    assert_eq!(chunks.len(), 3);
    assert_eq!(sent["model"], model);
    sent
}

fn zen_usage(cache_write_tokens: u64) -> Usage {
    Usage {
        input_tokens: 12,
        output_tokens: 3,
        cache_read_tokens: 8,
        cache_write_tokens,
    }
}

#[tokio::test]
async fn opencode_sends_claude_models_to_messages() {
    let events = [
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 2,
               "cache_read_input_tokens": 8, "cache_creation_input_tokens": 2}}}),
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hi"}}),
        json!({"type": "content_block_start", "content_block": {"type": "tool_use", "id": "c1", "name": "read"}}),
        json!({"type": "content_block_delta", "delta": {"type": "input_json_delta", "partial_json": "{\"path\":\"a\"}"}}),
        json!({"type": "content_block_stop"}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 3}}),
        json!({"type": "message_stop"}),
    ];
    let sent = zen_turn(
        "claude-x",
        "/v1/messages",
        "x-api-key: secret",
        &events,
        zen_usage(2),
    )
    .await;
    assert_eq!(sent["messages"][2]["content"][0]["type"], "tool_result");
}

#[tokio::test]
async fn opencode_sends_gpt_models_to_responses() {
    let events = [
        json!({"type": "response.output_text.delta", "delta": "Hi"}),
        json!({"type": "response.output_item.done", "item": {"type": "function_call",
               "id": "fc_1", "call_id": "c1", "name": "read", "arguments": "{\"path\":\"a\"}"}}),
        json!({"type": "response.completed", "response": {"error": null, "usage": {
               "input_tokens": 12, "output_tokens": 3,
               "input_tokens_details": {"cached_tokens": 8}}}}),
    ];
    let sent = zen_turn(
        "gpt-x",
        "/v1/responses",
        "authorization: bearer secret",
        &events,
        zen_usage(0),
    )
    .await;
    assert_eq!(sent["instructions"], "sys");
    assert_eq!(sent["store"], false);
    assert_eq!(sent["tools"][0]["name"], "read");
    assert_eq!(
        sent["input"],
        json!([
            {"role": "user", "content": "hi"},
            {"type": "function_call", "call_id": "c0", "name": "read", "arguments": "{}"},
            {"type": "function_call_output", "call_id": "c0", "output": "ok"},
        ])
    );
}

#[tokio::test]
async fn opencode_sends_other_models_to_chat_completions() {
    let events = [
        json!({"choices": [{"delta": {"content": "Hi"}}]}),
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
               "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}}]},
               "finish_reason": "tool_calls"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 12, "completion_tokens": 3,
               "prompt_tokens_details": {"cached_tokens": 8}}}),
    ];
    let sent = zen_turn(
        "deepseek-x",
        "/v1/chat/completions",
        "authorization: bearer secret",
        &events,
        zen_usage(0),
    )
    .await;
    assert_eq!(sent["messages"][3]["role"], "tool");
}

#[tokio::test]
async fn responses_failures_are_errors() {
    for events in [
        vec![json!({"type": "response.output_text.delta", "delta": "Hi"})],
        vec![json!({"type": "response.failed", "response": {"error": {"message": "no"}}})],
    ] {
        let (url, _server) = serve("200 OK", sse(&events)).await;
        let mut request = request();
        request.model = "gpt-x".into();
        let provider = OpencodeZen::new(&url, "k".into()).unwrap();
        let chunks: Vec<_> = provider.stream(request).collect().await;
        assert!(matches!(chunks.last(), Some(Err(_))), "{chunks:?}");
    }
}

/// What the Anthropic adapter sends for `model` at `level`, and its warnings.
async fn anthropic_reasoning(
    model: &str,
    level: Option<Effort>,
    max_tokens: Option<u32>,
) -> (Value, Vec<String>) {
    let (url, server) = serve("200 OK", sse(&[json!({"type": "message_stop"})])).await;
    let provider = Anthropic::new(&url, "secret".into()).unwrap();
    let request = Request {
        model: model.into(),
        reasoning: level,
        max_tokens,
        ..request()
    };
    let warnings = provider
        .stream(request)
        .filter_map(|c| async move {
            match c.unwrap() {
                Chunk::Warning(w) => Some(w),
                _ => None,
            }
        })
        .collect()
        .await;
    (server.await.unwrap().1, warnings)
}

#[tokio::test]
async fn anthropic_sends_the_reasoning_level_each_model_accepts() {
    let adaptive = json!({"type": "adaptive", "display": "summarized"});
    let budget = |n: u32| json!({"type": "enabled", "budget_tokens": n, "display": "summarized"});
    let disabled = json!({"type": "disabled"});
    let none = Value::Null;
    // Model, level, limit of the caller: `thinking`, effort, `max_tokens`, warned.
    #[rustfmt::skip]
    let cases = [
        ("claude-opus-5-5", None, None, &none, "", 8192, false),
        ("claude-haiku-4-5", None, None, &none, "", 8192, false),
        ("claude-opus-5-5", Some(Effort::Low), None, &adaptive, "low", 16384, false),
        ("claude-sonnet-4-6", Some(Effort::Medium), None, &adaptive, "medium", 16384, false),
        ("claude-opus-4-7", Some(Effort::High), None, &adaptive, "high", 32768, false),
        ("claude-fable-5-2", Some(Effort::Max), None, &adaptive, "max", 65536, false),
        ("claude-sonnet-5", Some(Effort::High), Some(1000), &adaptive, "high", 1000, false),
        ("claude-opus-5-5", Some(Effort::Off), None, &none, "low", 8192, true),
        ("claude-fable-5", Some(Effort::Off), None, &none, "low", 8192, true),
        ("claude-sonnet-9", Some(Effort::Off), None, &none, "low", 8192, true),
        ("claude-sonnet-5-5", Some(Effort::Off), None, &json!({"type": "between_tools"}), "", 8192, false),
        ("claude-sonnet-5", Some(Effort::Off), None, &disabled, "", 8192, false),
        ("claude-haiku-5-5", Some(Effort::Off), None, &disabled, "", 8192, false),
        ("claude-opus-4-8", Some(Effort::Off), None, &disabled, "", 8192, false),
        ("claude-haiku-4-5", Some(Effort::Off), None, &none, "", 8192, false),
        ("claude-haiku-4-5-20251001", Some(Effort::Low), None, &budget(2048), "", 10240, false),
        ("claude-sonnet-4-5", Some(Effort::Max), None, &budget(32768), "", 40960, false),
        ("claude-sonnet-4-20250514", Some(Effort::High), Some(8000), &budget(4000), "", 8000, false),
        ("claude-opus-4-1", Some(Effort::Max), None, &budget(23808), "", 32000, false),
        ("claude-haiku-4-5", Some(Effort::High), Some(1500), &none, "", 1500, true),
        ("claude-opus-4-5", Some(Effort::Max), None, &budget(32768), "high", 40960, true),
        ("claude-3-5-haiku-20241022", Some(Effort::High), None, &none, "", 8192, true),
        ("some-model", Some(Effort::High), None, &none, "", 8192, true),
    ];
    for (model, level, limit, thinking, effort, max_tokens, warned) in cases {
        let (sent, warnings) = anthropic_reasoning(model, level, limit).await;
        let case = format!("{model} {level:?}: {sent} {warnings:?}");
        assert_eq!(&sent["thinking"], thinking, "{case}");
        assert_eq!(
            sent["output_config"]["effort"].as_str().unwrap_or(""),
            effort,
            "{case}"
        );
        assert_eq!(sent["max_tokens"], max_tokens, "{case}");
        assert_eq!(!warnings.is_empty(), warned, "{case}");
    }
}

#[tokio::test]
async fn anthropic_warns_once_per_provider() {
    let provider = Anthropic::new("http://127.0.0.1:1", "x".into()).unwrap();
    let request = Request {
        reasoning: Some(Effort::High),
        ..request()
    };
    let mut first = provider.stream(request.clone());
    assert!(matches!(first.next().await, Some(Ok(Chunk::Warning(w))) if w.contains('m')));
    drop(first);
    let second = provider.stream(request).next().await;
    assert!(!matches!(second, Some(Ok(Chunk::Warning(_)))), "{second:?}");
}

#[tokio::test]
async fn anthropic_streams_reasoning_then_keeps_the_block() {
    let delta = |d: Value| json!({"type": "content_block_delta", "delta": d});
    let start = |b: Value| json!({"type": "content_block_start", "content_block": b});
    let stop = json!({"type": "content_block_stop"});
    let body = sse(&[
        start(json!({"type": "thinking", "thinking": ""})),
        delta(json!({"type": "thinking_delta", "thinking": "Let "})),
        delta(json!({"type": "thinking_delta", "thinking": "me"})),
        delta(json!({"type": "signature_delta", "signature": "sig"})),
        stop.clone(),
        // Reasoning kept back by the model: nothing to show.
        start(json!({"type": "thinking", "thinking": ""})),
        delta(json!({"type": "thinking_delta", "thinking": ""})),
        delta(json!({"type": "signature_delta", "signature": "sig2"})),
        stop,
        json!({"type": "message_stop"}),
    ]);
    let (url, _server) = serve("200 OK", body).await;
    let provider = Anthropic::new(&url, "x".into()).unwrap();
    let chunks: Vec<Chunk> = collect(&provider)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let block = |text: &str, signature: &str| {
        Chunk::Reasoning(Reasoning {
            text: text.into(),
            signature: Some(signature.into()),
            redacted: None,
        })
    };
    assert_eq!(
        chunks[..4],
        [
            Chunk::ReasoningDelta("Let ".into()),
            Chunk::ReasoningDelta("me".into()),
            block("Let me", "sig"),
            block("", "sig2"),
        ]
    );
}
