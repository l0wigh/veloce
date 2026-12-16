//! Both adapters against a fake local SSE server.

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use veloce_proto::{ContentPart, Message, Role, Usage};
use veloce_providers::{Anthropic, Chunk, Gemini, OpenAiCompat, Provider, ProviderError, Request};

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
    }
}

async fn collect(provider: &dyn Provider) -> Vec<Result<Chunk, ProviderError>> {
    provider.stream(request()).collect().await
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
    assert!(matches!(&chunks[0], Chunk::Reasoning(r) if r.text == "hm"));
    assert!(matches!(&chunks[1], Chunk::ToolCall(c)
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
