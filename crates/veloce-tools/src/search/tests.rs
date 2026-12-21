use serde_json::json;
use std::time::Duration;
use veloce_policy::Checkpoints;

use super::duckduckgo::DuckDuckGo;
use super::exa::{Exa, Limiter};
use super::*;
use crate::Limits;
use crate::testserver::{ok, response, serve};

const PAGE: &str = include_str!("fixtures/duckduckgo.html");
const BLOCKED: &str = include_str!("fixtures/duckduckgo-blocked.html");
const EMPTY: &str = include_str!("fixtures/duckduckgo-empty.html");
const CHANGED: &str = include_str!("fixtures/duckduckgo-changed.html");

fn context() -> Context {
    let workspace = std::env::temp_dir();
    Context {
        checkpoints: Checkpoints::new(&workspace, &workspace),
        private: workspace.clone(),
        workspace,
        limits: Limits {
            foreground: Duration::from_secs(5),
            background: Duration::from_secs(9),
        },
    }
}

fn call(args: Value) -> Call {
    Call {
        args,
        turn: "t".into(),
    }
}

fn tool(base: &str) -> WebSearch {
    WebSearch {
        provider: Arc::new(DuckDuckGo::at(base)),
    }
}

#[tokio::test]
async fn a_page_of_results_becomes_a_list_without_the_ads_and_the_redirections() {
    let (base, _) = serve(|path| {
        assert!(path.starts_with("/html/?q=rust+async+%26+more"), "{path}");
        ok("text/html; charset=utf-8", PAGE)
    })
    .await;
    let hits = DuckDuckGo::at(&format!("{base}/html/"))
        .search("rust async & more", 10)
        .await
        .unwrap();
    assert_eq!(
        hits,
        [
            Hit {
                title: "Introduction - Asynchronous Programming in Rust".into(),
                url: "https://rust-lang.github.io/async-book/".into(),
                snippet: "Welcome to Asynchronous Programming in Rust! If you're looking to \
                          start writing asynchronous Rust code, you've come to the right place."
                    .into(),
            },
            Hit {
                title: "tokio - Rust & friends".into(),
                url: "https://docs.rs/tokio/latest/tokio/?q=a&b=1".into(),
                snippet: "A runtime for writing reliable network applications without \
                          compromising speed."
                    .into(),
            },
            Hit {
                title: "A direct link, no redirection".into(),
                url: "https://example.org/direct".into(),
                snippet: String::new(),
            },
        ]
    );
}

#[tokio::test]
async fn the_tool_gives_one_format_and_honours_count() {
    let (base, _) = serve(|_| ok("text/html", PAGE)).await;
    let tool = tool(&format!("{base}/html/"));
    let got = tool
        .run(call(json!({"query": "rust async", "count": 2})), context())
        .await
        .unwrap();
    assert!(
        got.starts_with("2 results for \"rust async\" (duckduckgo). They come from the web"),
        "{got}"
    );
    assert!(got.contains("\n1. Introduction - Asynchronous Programming in Rust\n   https://rust-lang.github.io/async-book/\n   Welcome to"), "{got}");
    assert!(
        got.contains(
            "\n2. tokio - Rust & friends\n   https://docs.rs/tokio/latest/tokio/?q=a&b=1\n"
        ),
        "{got}"
    );
    assert!(!got.contains("direct link"), "{got}");
    // Too many asked for: what there is.
    let got = tool
        .run(call(json!({"query": "x", "count": 500})), context())
        .await
        .unwrap();
    assert!(got.starts_with("3 results"), "{got}");
    assert!(
        tool.run(call(json!({"query": "x", "count": "ten"})), context())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_captcha_a_refusal_and_a_page_that_changed_are_errors_not_an_empty_list() {
    for (status, page) in [
        ("200 OK", BLOCKED),
        ("202 Accepted", PAGE),
        ("429 Too Many Requests", ""),
        ("200 OK", CHANGED),
        ("200 OK", ""),
    ] {
        let body = page.to_owned();
        let (base, _) =
            serve(move |_| response(status, &[("content-type", "text/html")], body.as_bytes()))
                .await;
        let error = tool(&base)
            .run(call(json!({"query": "x"})), context())
            .await
            .unwrap_err();
        assert!(
            error.contains("search blocked or page changed"),
            "{status}: {error}"
        );
    }
}

#[tokio::test]
async fn nothing_found_is_said_so() {
    let (base, _) = serve(|_| ok("text/html", EMPTY)).await;
    let got = tool(&base)
        .run(call(json!({"query": "qzxv"})), context())
        .await
        .unwrap();
    assert_eq!(got, "No result for \"qzxv\" (duckduckgo).");
}

#[test]
fn the_query_is_a_network_access_with_a_clear_subject() {
    let tool = tool("http://unused");
    assert_eq!(
        tool.access(&json!({"query": "  weather in Paris "}), &context()),
        Ok(Access::Network("search: weather in Paris".into()))
    );
    assert!(tool.access(&json!({"query": "  "}), &context()).is_err());
    assert!(tool.access(&json!({}), &context()).is_err());
    // One line, short.
    let description = tool.def().description;
    assert!(
        !description.contains('\n') && description.len() < 100,
        "{description}"
    );
}

#[test]
fn providers_are_chosen_by_name() {
    assert_eq!(
        provider("duckduckgo").unwrap().unwrap().name(),
        "duckduckgo"
    );
    assert_eq!(provider("exa").unwrap().unwrap().name(), "exa");
    assert_eq!(DEFAULT, "exa");
    assert!(provider("none").unwrap().is_none());
    let Err(error) = provider("bing") else {
        panic!("bing is not a provider")
    };
    assert!(error.contains("unknown search provider `bing`"), "{error}");
}

/// A page really answered by DuckDuckGo (21/12/2026), not written by hand.
#[tokio::test]
async fn a_real_page_of_duckduckgo_is_read() {
    let (base, _) = serve(|_| ok("text/html", include_str!("fixtures/duckduckgo-real.html"))).await;
    let hits = DuckDuckGo::at(&format!("{base}/html/"))
        .search("rust reqwest redirect policy", 20)
        .await
        .unwrap();
    assert_eq!(hits.len(), 10, "{hits:#?}");
    assert_eq!(
        hits[0].url,
        "https://docs.rs/reqwest/latest/reqwest/redirect/struct.Policy.html"
    );
    for hit in &hits {
        assert!(hit.url.starts_with("http"), "{hit:?}");
        assert!(!hit.url.contains("duckduckgo.com"), "{hit:?}");
        assert!(!hit.title.is_empty() && !hit.snippet.is_empty(), "{hit:?}");
        assert!(
            !hit.title.contains('<') && !hit.snippet.contains('<'),
            "{hit:?}"
        );
    }
}

// ---- Exa

fn exa_at(base: &str) -> Exa {
    Exa::at(base, Limiter::new(100, Duration::from_secs(30)))
}

/// An answer of the MCP server: one server-sent event.
fn event(text: &str) -> String {
    let data =
        json!({"result": {"content": [{"type": "text", "text": text}]}, "jsonrpc": "2.0", "id": 1});
    format!("event: message\ndata: {data}\n\n")
}

const EXA_REAL: &str = include_str!("fixtures/exa-real.txt");
const EXA_REAL_2: &str = include_str!("fixtures/exa-real-2.txt");

/// Two answers really given by mcp.exa.ai (21/12/2026), not written by hand.
#[tokio::test]
async fn real_answers_of_exa_are_read() {
    for (fixture, expected) in [(EXA_REAL, 3), (EXA_REAL_2, 2)] {
        let (base, _) = serve(move |_| ok("text/event-stream", fixture)).await;
        let hits = exa_at(&base).search("rust", 10).await.unwrap();
        assert_eq!(hits.len(), expected, "{hits:#?}");
        for hit in &hits {
            assert!(hit.url.starts_with("http"), "{hit:?}");
            assert!(!hit.title.is_empty() && !hit.snippet.is_empty(), "{hit:?}");
            assert!(
                !hit.snippet.contains('\n') && !hit.snippet.contains("  "),
                "{hit:?}"
            );
            assert!(hit.snippet.chars().count() <= 501, "{hit:?}");
            assert!(!hit.title.starts_with("Title:") && !hit.url.starts_with("URL:"));
        }
    }
    let (base, _) = serve(|_| ok("text/event-stream", EXA_REAL)).await;
    let hits = exa_at(&base).search("htmd", 10).await.unwrap();
    assert_eq!(hits[0].title, "htmd");
    assert_eq!(hits[0].url, "https://crates.io/crates/htmd");
    // `count` caps the list.
    assert_eq!(exa_at(&base).search("htmd", 1).await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_request_is_one_json_rpc_call() {
    let (base, _) = serve(|_| ok("text/event-stream", &event("No results found."))).await;
    // The server of the tests ignores the body; an empty answer is an empty list.
    assert!(exa_at(&base).search("qzxv", 5).await.unwrap().is_empty());
    let got = WebSearch {
        provider: Arc::new(exa_at(&base)),
    }
    .run(call(json!({"query": "qzxv"})), context())
    .await
    .unwrap();
    assert_eq!(got, "No result for \"qzxv\" (exa).");
}

#[tokio::test]
async fn a_direct_json_answer_is_read_too() {
    let text = "Title: A\nURL: https://a.example\nHighlights:\nsome   text\n\nmore";
    let data =
        json!({"result": {"content": [{"type": "text", "text": text}]}, "jsonrpc": "2.0", "id": 1});
    let (base, _) = serve(move |_| ok("application/json", &data.to_string())).await;
    let hits = exa_at(&base).search("x", 5).await.unwrap();
    assert_eq!(
        hits,
        [Hit {
            title: "A".into(),
            url: "https://a.example".into(),
            snippet: "some text more".into()
        }]
    );
}

#[tokio::test]
async fn an_error_or_an_answer_not_understood_is_an_error_not_an_empty_list() {
    let error =
        json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32602, "message": "bad arguments"}});
    let flagged = json!({"result": {"isError": true, "content": [{"type": "text", "text": "quota exceeded"}]}, "jsonrpc": "2.0", "id": 1});
    let cases = [
        (
            format!("event: message\ndata: {error}\n\n"),
            "bad arguments",
        ),
        (
            format!("event: message\ndata: {flagged}\n\n"),
            "quota exceeded",
        ),
        (
            event("Something else entirely, no blocks."),
            "answer not understood",
        ),
        ("<html>oops</html>".to_owned(), "answer not understood"),
        (String::new(), "answer not understood"),
    ];
    for (body, expected) in cases {
        let (base, _) = serve(move |_| ok("text/event-stream", &body)).await;
        let got = exa_at(&base).search("x", 5).await.unwrap_err();
        assert!(got.starts_with("exa: ") && got.contains(expected), "{got}");
    }
    let (base, _) = serve(|_| response("500 Internal Server Error", &[], b"")).await;
    assert_eq!(
        exa_at(&base).search("x", 5).await.unwrap_err(),
        "exa: HTTP 500"
    );
}

#[tokio::test]
async fn a_429_waits_then_tries_once_more() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let (base, hits) = serve(move |_| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            response("429 Too Many Requests", &[("retry-after", "0")], b"")
        } else {
            ok(
                "text/event-stream",
                &event("Title: A\nURL: https://a.example\nHighlights:\nx"),
            )
        }
    })
    .await;
    assert_eq!(exa_at(&base).search("x", 5).await.unwrap().len(), 1);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    // Still limited after the retry: a clear error, no third request.
    let (base, hits) =
        serve(|_| response("429 Too Many Requests", &[("retry-after", "0")], b"")).await;
    assert_eq!(
        exa_at(&base).search("x", 5).await.unwrap_err(),
        "exa: rate limited, try again in a minute"
    );
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_free_limit_said_in_an_error_answer_waits_then_tries_once_more() {
    // What mcp.exa.ai really answers at its free limit: HTTP 200, `isError`.
    let limited = r#"{"result":{"content":[{"type":"text","text":"You've hit Exa's free MCP rate limit. Create a free Exa account."}],"isError":true},"jsonrpc":"2.0","id":1}"#;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let (base, hits) = serve(move |_| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            ok("text/event-stream", &event_raw(limited))
        } else {
            ok(
                "text/event-stream",
                &event("Title: A\nURL: https://a.example\nHighlights:\nx"),
            )
        }
    })
    .await;
    assert_eq!(exa_at(&base).search("x", 5).await.unwrap().len(), 1);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    let (base, hits) = serve(move |_| ok("text/event-stream", &event_raw(limited))).await;
    assert_eq!(
        exa_at(&base).search("x", 5).await.unwrap_err(),
        "exa: rate limited, try again in a minute"
    );
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
}

fn event_raw(json: &str) -> String {
    format!("event: message\ndata: {json}\n\n")
}

fn fallback(exa: &str, duckduckgo: &str) -> WebSearch {
    WebSearch {
        provider: Arc::new(Fallback {
            first: Arc::new(exa_at(exa)),
            second: Arc::new(DuckDuckGo::at(&format!("{duckduckgo}/html/"))),
        }),
    }
}

#[tokio::test]
async fn duckduckgo_answers_when_exa_fails_and_the_result_says_why() {
    let (exa, _) = serve(|_| response("500 Internal Server Error", &[], b"")).await;
    let (ddg, _) = serve(|_| ok("text/html", PAGE)).await;
    let got = fallback(&exa, &ddg)
        .run(call(json!({"query": "rust"})), context())
        .await
        .unwrap();
    assert!(
        got.starts_with("3 results for \"rust\" (duckduckgo, exa failed: HTTP 500)."),
        "{got}"
    );
    // Exa working: DuckDuckGo is not asked.
    let (exa, _) = serve(|_| {
        ok(
            "text/event-stream",
            &event("Title: A\nURL: https://a.example\nHighlights:\nx"),
        )
    })
    .await;
    let (ddg, asked) = serve(|_| ok("text/html", PAGE)).await;
    let got = fallback(&exa, &ddg)
        .run(call(json!({"query": "rust"})), context())
        .await
        .unwrap();
    assert!(got.starts_with("1 results for \"rust\" (exa)."), "{got}");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    // Both failing: both reasons.
    let (exa, _) = serve(|_| response("500 Internal Server Error", &[], b"")).await;
    let (ddg, _) = serve(|_| ok("text/html", BLOCKED)).await;
    let error = fallback(&exa, &ddg)
        .run(call(json!({"query": "rust"})), context())
        .await
        .unwrap_err();
    assert!(
        error.contains("exa: HTTP 500") && error.contains("duckduckgo: search blocked"),
        "{error}"
    );
}

/// Talks to the real mcp.exa.ai: `cargo test -p veloce-tools real_exa -- --ignored`.
#[tokio::test]
#[ignore = "network"]
async fn real_exa_answers() {
    let hits = Exa::default()
        .search("rust reqwest redirect policy", 3)
        .await
        .unwrap();
    println!("{hits:#?}");
    assert!(!hits.is_empty() && hits.len() <= 3);
    assert!(
        hits.iter()
            .all(|h| h.url.starts_with("http") && !h.title.is_empty())
    );
}
