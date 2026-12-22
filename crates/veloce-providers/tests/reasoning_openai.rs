//! The reasoning level on the OpenAI-like and Gemini adapters, against a fake
//! server.

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use veloce_proto::{Effort, Message, Role};
use veloce_providers::{Chunk, Gemini, OpenAiCompat, OpencodeZen, Provider, Request};

/// Answers one request per reply, in order; the received bodies come out of the
/// channel.
async fn serve(replies: Vec<(&'static str, String)>) -> (String, UnboundedReceiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sender, receiver) = unbounded_channel();
    tokio::spawn(async move {
        for (status, body) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let request = loop {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                data.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&data);
                if let Some((_, rest)) = text.split_once("\r\n\r\n")
                    && let Ok(json) = serde_json::from_str::<Value>(rest)
                {
                    break json;
                }
                assert!(n > 0, "incomplete request");
            };
            sender.send(request).unwrap();
            let reply = format!("HTTP/1.1 {status}\r\nconnection: close\r\n\r\n{body}");
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    (url, receiver)
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|e| format!("data: {e}\n\n")).collect()
}

fn chat_ok() -> (&'static str, String) {
    let body = sse(&[json!({"choices": [{"delta": {"content": "ok"}, "finish_reason": "stop"}]})]);
    ("200 OK", body)
}

fn gemini_ok() -> (&'static str, String) {
    let body = sse(&[json!({"candidates": [{"finishReason": "STOP"}]})]);
    ("200 OK", body)
}

fn responses_ok() -> (&'static str, String) {
    let body = sse(&[json!({"type": "response.completed", "response": {}})]);
    ("200 OK", body)
}

fn refusal(message: &str) -> (&'static str, String) {
    ("400 Bad Request", json!({"error": message}).to_string())
}

fn request(model: &str, reasoning: Option<Effort>) -> Request {
    Request {
        model: model.into(),
        system: String::new(),
        messages: vec![Message::text(Role::User, "hi")],
        max_tokens: None,
        tools: Vec::new(),
        session: None,
        reasoning,
    }
}

async fn run(provider: &dyn Provider, model: &str, reasoning: Option<Effort>) -> Vec<Chunk> {
    provider
        .stream(request(model, reasoning))
        .map(Result::unwrap)
        .collect()
        .await
}

fn warnings(chunks: &[Chunk]) -> usize {
    chunks
        .iter()
        .filter(|c| matches!(c, Chunk::Warning(_)))
        .count()
}

/// The body sent for one request.
async fn sent(
    build: impl Fn(&str) -> Box<dyn Provider>,
    ok: (&'static str, String),
    model: &str,
    reasoning: Option<Effort>,
) -> Value {
    let (url, mut bodies) = serve(vec![ok]).await;
    run(build(&url).as_ref(), model, reasoning).await;
    bodies.recv().await.unwrap()
}

fn openai(url: &str) -> Box<dyn Provider> {
    Box::new(OpenAiCompat::new(url, None).unwrap())
}

/// The fake server, addressed with a path that names OpenRouter.
fn openrouter(url: &str) -> Box<dyn Provider> {
    openai(&format!("{url}/openrouter.ai/api/v1"))
}

fn gemini(url: &str) -> Box<dyn Provider> {
    Box::new(Gemini::new(url, "k".into()).unwrap())
}

fn zen(url: &str) -> Box<dyn Provider> {
    Box::new(OpencodeZen::new(url, "k".into()).unwrap())
}

#[tokio::test]
async fn chat_completions_sends_the_level() {
    let none = sent(openai, chat_ok(), "m", None).await;
    assert!(none.get("reasoning_effort").is_none() && none.get("reasoning").is_none());
    for (effort, value) in [
        (Effort::Off, "none"),
        (Effort::Low, "low"),
        (Effort::Medium, "medium"),
        (Effort::High, "high"),
        (Effort::Max, "max"),
    ] {
        let body = sent(openai, chat_ok(), "m", Some(effort)).await;
        assert_eq!(body["reasoning_effort"], value);
        let body = sent(openrouter, chat_ok(), "m", Some(effort)).await;
        assert_eq!(body["reasoning"], json!({"effort": value}));
        assert!(body.get("reasoning_effort").is_none());
    }
}

#[tokio::test]
async fn a_refused_level_is_dropped_and_reported_once() {
    let no = "\"m\" does not support thinking";
    let (url, mut bodies) = serve(vec![
        refusal(no),
        chat_ok(),
        chat_ok(),
        refusal(no),
        chat_ok(),
    ])
    .await;
    let provider = openai(&url);

    let first = run(provider.as_ref(), "m", Some(Effort::High)).await;
    assert_eq!(warnings(&first), 1);
    assert!(matches!(&first[0], Chunk::Warning(w) if w.contains('m') && w.contains("high")));
    assert!(first.contains(&Chunk::Text("ok".into())));
    assert_eq!(bodies.recv().await.unwrap()["reasoning_effort"], "high");
    assert!(
        bodies
            .recv()
            .await
            .unwrap()
            .get("reasoning_effort")
            .is_none()
    );

    // Remembered: no second refusal, no second warning.
    assert_eq!(
        warnings(&run(provider.as_ref(), "m", Some(Effort::High)).await),
        0
    );
    assert!(
        bodies
            .recv()
            .await
            .unwrap()
            .get("reasoning_effort")
            .is_none()
    );

    // Another model is tried again, still without repeating the warning.
    assert_eq!(
        warnings(&run(provider.as_ref(), "n", Some(Effort::High)).await),
        0
    );
    assert_eq!(bodies.recv().await.unwrap()["reasoning_effort"], "high");
}

#[tokio::test]
async fn max_falls_back_to_high() {
    let (url, mut bodies) = serve(vec![
        refusal("Unsupported value: 'reasoning_effort' does not support 'max'"),
        chat_ok(),
    ])
    .await;
    let chunks = run(openai(&url).as_ref(), "m", Some(Effort::Max)).await;
    assert_eq!(warnings(&chunks), 1);
    assert_eq!(bodies.recv().await.unwrap()["reasoning_effort"], "max");
    assert_eq!(bodies.recv().await.unwrap()["reasoning_effort"], "high");
}

#[tokio::test]
async fn unrelated_errors_are_not_retried() {
    let (url, mut bodies) = serve(vec![refusal("unknown model")]).await;
    let chunks: Vec<_> = openai(&url)
        .stream(request("m", Some(Effort::High)))
        .collect()
        .await;
    assert!(matches!(&chunks[..], [Err(_)]), "{chunks:?}");
    bodies.recv().await.unwrap();
    assert!(bodies.recv().await.is_none());
}

#[tokio::test]
async fn chat_completions_streams_reasoning() {
    for (delta, kept) in [
        (json!({"reasoning_content": "hm"}), true),
        (json!({"reasoning": "hm"}), false),
        (
            json!({"reasoning_details": [{"type": "reasoning.text", "text": "hm"}]}),
            false,
        ),
        // Both forms at once are one piece of reasoning.
        (
            json!({"reasoning": "hm", "reasoning_details": [{"text": "hm"}]}),
            false,
        ),
    ] {
        let body = sse(&[json!({"choices": [{"delta": delta, "finish_reason": "stop"}]})]);
        let (url, _bodies) = serve(vec![("200 OK", body)]).await;
        let chunks = run(openai(&url).as_ref(), "m", None).await;
        assert_eq!(chunks[0], Chunk::ReasoningDelta("hm".into()));
        assert_eq!(
            matches!(&chunks[1], Chunk::Reasoning(r) if r.text == "hm"),
            kept,
            "{chunks:?}"
        );
        assert_eq!(chunks.len(), if kept { 3 } else { 2 });
    }
}

/// Mistral streams `content` as a list of `thinking` and `text` parts.
#[tokio::test]
async fn chat_completions_reads_content_parts() {
    let body = sse(&[
        json!({"choices": [{"delta": {"content": [
            {"type": "thinking", "thinking": [{"type": "text", "text": "hm"}]}
        ]}}]}),
        json!({"choices": [{"delta": {"content": [{"type": "text", "text": "OK"}]},
            "finish_reason": "stop"}]}),
    ]);
    let (url, _bodies) = serve(vec![("200 OK", body)]).await;
    let chunks = run(openai(&url).as_ref(), "m", None).await;
    assert_eq!(
        &chunks[..2],
        [Chunk::ReasoningDelta("hm".into()), Chunk::Text("OK".into())],
        "{chunks:?}"
    );
}

#[tokio::test]
async fn responses_sends_the_level_and_streams_summaries() {
    let none = sent(zen, responses_ok(), "gpt-x", None).await;
    assert!(none.get("reasoning").is_none());
    let body = sent(zen, responses_ok(), "gpt-x", Some(Effort::Medium)).await;
    assert_eq!(
        body["reasoning"],
        json!({"effort": "medium", "summary": "auto"})
    );
    let body = sent(zen, responses_ok(), "gpt-x", Some(Effort::Off)).await;
    assert_eq!(body["reasoning"], json!({"effort": "none"}));

    let events = sse(&[
        json!({"type": "response.reasoning_summary_part.added"}),
        json!({"type": "response.reasoning_summary_text.delta", "delta": "a"}),
        json!({"type": "response.reasoning_summary_part.added"}),
        json!({"type": "response.reasoning_text.delta", "delta": "b"}),
        json!({"type": "response.completed", "response": {}}),
    ]);
    let (url, _bodies) = serve(vec![("200 OK", events)]).await;
    let chunks = run(zen(&url).as_ref(), "gpt-x", None).await;
    assert_eq!(
        chunks[..3],
        ["a", "\n\n", "b"].map(|t| Chunk::ReasoningDelta(t.into()))
    );
}

#[tokio::test]
async fn responses_keeps_the_level_when_summaries_are_refused() {
    let (url, mut bodies) = serve(vec![
        refusal("Your organization must be verified to generate reasoning summaries"),
        responses_ok(),
    ])
    .await;
    let chunks = run(zen(&url).as_ref(), "gpt-x", Some(Effort::High)).await;
    assert_eq!(warnings(&chunks), 0);
    bodies.recv().await.unwrap();
    assert_eq!(
        bodies.recv().await.unwrap()["reasoning"],
        json!({"effort": "high"})
    );
}

#[tokio::test]
async fn gemini_sends_a_budget_or_a_level() {
    let none = sent(gemini, gemini_ok(), "gemini-3.6-flash", None).await;
    assert!(none.get("generationConfig").is_none());
    for (model, effort, expected) in [
        (
            "gemini-2.5-flash",
            Effort::Off,
            json!({"thinkingBudget": 0}),
        ),
        (
            "gemini-2.5-pro",
            Effort::Off,
            json!({"thinkingBudget": 128}),
        ),
        (
            "gemini-2.5-pro",
            Effort::Max,
            json!({"thinkingBudget": 32768, "includeThoughts": true}),
        ),
        (
            "gemini-3.6-flash",
            Effort::Off,
            json!({"thinkingLevel": "minimal"}),
        ),
        (
            "gemini-3.1-pro-preview",
            Effort::Off,
            json!({"thinkingLevel": "low"}),
        ),
        (
            "gemini-3.6-flash",
            Effort::Max,
            json!({"thinkingLevel": "high", "includeThoughts": true}),
        ),
        (
            "gemini-4-neon",
            Effort::Max,
            json!({"thinkingLevel": "xhigh", "includeThoughts": true}),
        ),
    ] {
        let body = sent(gemini, gemini_ok(), model, Some(effort)).await;
        assert_eq!(
            body["generationConfig"]["thinkingConfig"], expected,
            "{model}"
        );
    }
}

#[tokio::test]
async fn gemini_streams_thoughts_apart_from_the_text() {
    let events = sse(&[json!({"candidates": [{"content": {"parts": [
        {"text": "hm", "thought": true}, {"text": "Hi"}]}, "finishReason": "STOP"}]})]);
    let (url, _bodies) = serve(vec![("200 OK", events)]).await;
    let chunks = run(gemini(&url).as_ref(), "gemini-3.6-flash", Some(Effort::Low)).await;
    assert_eq!(chunks[0], Chunk::ReasoningDelta("hm".into()));
    assert_eq!(chunks[1], Chunk::Text("Hi".into()));
}
