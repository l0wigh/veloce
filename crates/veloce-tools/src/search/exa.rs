//! Exa, through its hosted MCP server (`mcp.exa.ai/mcp`): no key, one JSON-RPC
//! call, answered as a server-sent event. The free tier has a rate limit that
//! Exa does not publish, so the requests of the whole process are paced.
//! Everything that depends on Exa is in this file.

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};

use super::{Hit, SearchProvider};

const BASE: &str = "https://mcp.exa.ai/mcp";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BODY: usize = 2 * 1024 * 1024;
const SNIPPET_CHARS: usize = 500;
/// At most this many requests in any window of this length, process-wide.
const BURST: usize = 4;
const WINDOW: Duration = Duration::from_secs(30);
const RETRY_AFTER_MAX: u64 = 30;
const RETRY_AFTER_DEFAULT: u64 = 10;
const LIMITED: &str = "exa: rate limited, try again in a minute";

/// A sliding window: at most `max` requests in any `window`.
pub struct Limiter {
    max: usize,
    window: Duration,
    taken: Mutex<VecDeque<Instant>>,
}

impl Limiter {
    pub fn new(max: usize, window: Duration) -> Self {
        Limiter {
            max,
            window,
            taken: Mutex::new(VecDeque::new()),
        }
    }

    /// Takes a place at `now`, or says how long to wait for one.
    fn try_take(&self, now: Instant) -> Option<Duration> {
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        while taken
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= self.window)
        {
            taken.pop_front();
        }
        if taken.len() < self.max {
            taken.push_back(now);
            return None;
        }
        let oldest = taken.front().copied().unwrap_or(now);
        Some((oldest + self.window).saturating_duration_since(now))
    }

    /// Waits, never fails, until a place is free.
    async fn acquire(&self) {
        while let Some(wait) = self.try_take(Instant::now()) {
            tokio::time::sleep(wait.max(Duration::from_millis(10))).await;
        }
    }
}

/// Shared by every bot: the limit is Exa's, not the bot's.
static LIMITER: LazyLock<Arc<Limiter>> = LazyLock::new(|| Arc::new(Limiter::new(BURST, WINDOW)));

pub struct Exa {
    base: String,
    limiter: Arc<Limiter>,
    /// The wait before the retry when Exa says, in an `isError` answer, that
    /// the free limit is reached.
    limit_wait: Duration,
}

impl Default for Exa {
    fn default() -> Self {
        Exa {
            base: BASE.into(),
            limiter: LIMITER.clone(),
            limit_wait: Duration::from_secs(RETRY_AFTER_DEFAULT),
        }
    }
}

impl Exa {
    /// Another address and its own limiter, for a server of the tests.
    #[cfg(test)]
    pub fn at(base: &str, limiter: Limiter) -> Self {
        Exa {
            base: base.into(),
            limiter: Arc::new(limiter),
            limit_wait: Duration::ZERO,
        }
    }
}

/// What one HTTP exchange gave.
enum Reply {
    Body {
        sse: bool,
        text: String,
    },
    /// HTTP 429, with the seconds of `Retry-After` when it came.
    Limited(Option<u64>),
}

impl Exa {
    async fn once(&self, query: &str, count: usize) -> Result<Reply, String> {
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "Mozilla/5.0 (compatible; veloce/",
                env!("CARGO_PKG_VERSION"),
                ")"
            ))
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| e.to_string())?;
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "web_search_exa", "arguments": {
                "query": query, "numResults": count, "objective": query,
            }},
        });
        let mut response = client
            .post(&self.base)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| format!("exa: {e}"))?;
        let status = response.status().as_u16();
        if status == 429 {
            let after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok());
            return Ok(Reply::Limited(after));
        }
        let sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("event-stream"));
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| format!("exa: {e}"))? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BODY {
                break;
            }
        }
        if status != 200 {
            return Err(format!("exa: HTTP {status}"));
        }
        Ok(Reply::Body {
            sse,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        })
    }
}

impl SearchProvider for Exa {
    fn name(&self) -> &'static str {
        "exa"
    }

    fn search<'a>(
        &'a self,
        query: &'a str,
        count: usize,
    ) -> BoxFuture<'a, Result<Vec<Hit>, String>> {
        async move {
            self.limiter.acquire().await;
            // Exa says its free limit two ways: HTTP 429, or HTTP 200 with
            // `isError` and a text about the rate limit. Both wait, then one retry.
            let wait = match self.once(query, count).await? {
                Reply::Limited(after) => {
                    Duration::from_secs(after.unwrap_or(RETRY_AFTER_DEFAULT).min(RETRY_AFTER_MAX))
                }
                Reply::Body { sse, text } => match parse(sse, &text, count) {
                    Err(e) if is_rate_limit(&e) => self.limit_wait,
                    other => return other,
                },
            };
            tokio::time::sleep(wait).await;
            self.limiter.acquire().await;
            match self.once(query, count).await? {
                Reply::Limited(_) => Err(LIMITED.into()),
                Reply::Body { sse, text } => match parse(sse, &text, count) {
                    Err(e) if is_rate_limit(&e) => Err(LIMITED.into()),
                    other => other,
                },
            }
        }
        .boxed()
    }
}

/// The hits of an answer, or why there are none.
fn parse(sse: bool, body: &str, count: usize) -> Result<Vec<Hit>, String> {
    let answer = rpc_answer(sse, body)?;
    if let Some(error) = answer.get("error") {
        let message = error["message"].as_str().unwrap_or("error");
        return Err(format!("exa: {}", short(message)));
    }
    let text: String = answer["result"]["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .ok_or(NOT_UNDERSTOOD)?;
    if answer["result"]["isError"].as_bool() == Some(true) {
        return Err(format!("exa: {}", short(&text)));
    }
    let hits = blocks(&text, count);
    if hits.is_empty() && !is_empty_answer(&text) {
        return Err(NOT_UNDERSTOOD.into());
    }
    Ok(hits)
}

const NOT_UNDERSTOOD: &str = "exa: answer not understood";

/// The error of an `isError` answer that is Exa's free rate limit.
fn is_rate_limit(error: &str) -> bool {
    error.to_lowercase().contains("rate limit")
}

fn is_empty_answer(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    text.is_empty() || text.starts_with("no result") || text.starts_with("no search result")
}

/// The JSON-RPC message, from an event stream or from a plain JSON body.
fn rpc_answer(sse: bool, body: &str) -> Result<Value, String> {
    let direct = || serde_json::from_str::<Value>(body.trim()).ok();
    if !sse && let Some(v) = direct() {
        return Ok(v);
    }
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
        .or_else(direct)
        .ok_or_else(|| NOT_UNDERSTOOD.to_owned())
}

/// A block starts at a `Title:` line followed by a `URL:` line.
fn blocks(text: &str, count: usize) -> Vec<Hit> {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            lines[i].starts_with("Title: ")
                && lines.get(i + 1).is_some_and(|l| l.starts_with("URL: "))
        })
        .collect();
    let mut hits = Vec::new();
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(lines.len());
        let block = &lines[start..end];
        let title = block[0].trim_start_matches("Title: ").trim().to_owned();
        let url = block[1].trim_start_matches("URL: ").trim().to_owned();
        let snippet = block
            .iter()
            .position(|l| l.trim_end() == "Highlights:")
            .map(|p| block[p + 1..].join(" "))
            .unwrap_or_default();
        hits.push(Hit {
            title,
            url,
            snippet: cut(&snippet, SNIPPET_CHARS),
        });
        if hits.len() == count {
            break;
        }
    }
    hits
}

/// Spaces compacted, at most `max` characters.
fn cut(text: &str, max: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= max {
        return compact;
    }
    let mut out: String = compact.chars().take(max).collect();
    out.push('…');
    out
}

fn short(text: &str) -> String {
    cut(text, 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limiter_gives_four_places_then_says_when_the_next_one_is_free() {
        let limiter = Limiter::new(4, Duration::from_secs(30));
        let t0 = Instant::now();
        for i in 0..4 {
            assert_eq!(limiter.try_take(t0 + Duration::from_secs(i)), None);
        }
        // The fifth waits for the first to leave the window (t0 + 30 s).
        assert_eq!(
            limiter.try_take(t0 + Duration::from_secs(10)),
            Some(Duration::from_secs(20))
        );
        // A refusal takes no place.
        assert_eq!(limiter.try_take(t0 + Duration::from_secs(30)), None);
        // Now t0+1..t0+3 and t0+30 are in the window: the next waits for t0+1.
        assert_eq!(
            limiter.try_take(t0 + Duration::from_secs(30)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(limiter.try_take(t0 + Duration::from_secs(31)), None);
    }

    #[test]
    fn long_snippets_are_cut_on_a_character() {
        let long = "é ".repeat(600);
        let out = cut(&long, 500);
        assert_eq!(out.chars().count(), 501);
        assert!(out.ends_with('…'));
    }
}
