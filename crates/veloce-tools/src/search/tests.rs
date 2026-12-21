use serde_json::json;
use std::time::Duration;
use veloce_policy::Checkpoints;

use super::duckduckgo::DuckDuckGo;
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
        assert!(!hit.title.contains('<') && !hit.snippet.contains('<'), "{hit:?}");
    }
}
