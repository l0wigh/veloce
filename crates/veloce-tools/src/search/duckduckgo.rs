//! DuckDuckGo, through its page without JavaScript (`html.duckduckgo.com/html/`):
//! no key, but a page that may change or answer a captcha. Everything that
//! depends on it is in this file.

use std::sync::LazyLock;
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use regex::Regex;
use reqwest::Url;

use super::{Hit, SearchProvider};

const BASE: &str = "https://html.duckduckgo.com/html/";
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PAGE: usize = 2 * 1024 * 1024;
const BLOCKED: &str = "duckduckgo: search blocked or page changed";

pub struct DuckDuckGo {
    base: String,
}

impl Default for DuckDuckGo {
    fn default() -> Self {
        DuckDuckGo { base: BASE.into() }
    }
}

impl DuckDuckGo {
    /// Another address, for a server of the tests.
    #[cfg(test)]
    pub fn at(base: &str) -> Self {
        DuckDuckGo { base: base.into() }
    }
}

impl SearchProvider for DuckDuckGo {
    fn name(&self) -> &'static str {
        "duckduckgo"
    }

    fn search<'a>(
        &'a self,
        query: &'a str,
        count: usize,
    ) -> BoxFuture<'a, Result<Vec<Hit>, String>> {
        async move {
            let mut url = Url::parse(&self.base).map_err(|e| e.to_string())?;
            url.query_pairs_mut().append_pair("q", query);
            let client = reqwest::Client::builder()
                .user_agent(concat!(
                    "Mozilla/5.0 (compatible; veloce/",
                    env!("CARGO_PKG_VERSION"),
                    ")"
                ))
                .timeout(TIMEOUT)
                .build()
                .map_err(|e| e.to_string())?;
            let mut response = client
                .get(url)
                .header("accept", "text/html")
                .send()
                .await
                .map_err(|e| format!("duckduckgo: {e}"))?;
            let status = response.status().as_u16();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_PAGE {
                    break;
                }
            }
            parse(status, &String::from_utf8_lossy(&body), count)
        }
        .boxed()
    }
}

static RESULT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\s([^>]*class="[^"]*\bresult__a\b[^"]*"[^>]*)>(.*?)</a\s*>"#).ok()
});
static HREF: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"(?i)\bhref="([^"]*)""#).ok());
static SNIPPET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<(?:a|div|td)\s[^>]*class="[^"]*\bresult__snippet\b[^"]*"[^>]*>(.*?)</(?:a|div|td)\s*>"#,
    )
    .ok()
});
static TAGS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").ok());

/// The results of a page, or why there are none.
fn parse(status: u16, html: &str, count: usize) -> Result<Vec<Hit>, String> {
    // A captcha comes with a 202, or as a page that has no result in it.
    let challenge = ["anomaly-modal", "bots use DuckDuckGo", "challenge-form"];
    if matches!(status, 202 | 403 | 429) || challenge.iter().any(|c| html.contains(c)) {
        return Err(format!("{BLOCKED} (HTTP {status})"));
    }
    let (Some(result), Some(href), Some(snippet)) = (&*RESULT, &*HREF, &*SNIPPET) else {
        return Err(BLOCKED.into());
    };
    let found: Vec<_> = result.captures_iter(html).collect();
    let mut hits = Vec::new();
    for (i, caps) in found.iter().enumerate() {
        let (Some(whole), Some(attrs), Some(title)) = (caps.get(0), caps.get(1), caps.get(2))
        else {
            continue;
        };
        let Some(url) = href
            .captures(attrs.as_str())
            .and_then(|c| c.get(1))
            .and_then(|h| target(h.as_str()))
        else {
            continue;
        };
        // What lies between this result and the next holds its snippet.
        let next = found
            .get(i + 1)
            .and_then(|c| c.get(0))
            .map_or(html.len(), |m| m.start());
        let text = snippet
            .captures(&html[whole.end()..next])
            .and_then(|c| c.get(1))
            .map_or(String::new(), |s| plain(s.as_str()));
        hits.push(Hit {
            title: plain(title.as_str()),
            url,
            snippet: text,
        });
        if hits.len() == count {
            break;
        }
    }
    // An honest "nothing found" is a page of its own: any other is a change.
    if hits.is_empty() && !html.contains("no-results") {
        return Err(BLOCKED.into());
    }
    Ok(hits)
}

/// The page a result leads to: the address behind the redirection of
/// DuckDuckGo, or the link itself. None for an advertisement.
fn target(href: &str) -> Option<String> {
    let href = decode(href);
    let full = match href.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => href,
    };
    let url = Url::parse(&full).ok()?;
    let real = if url.host_str() == Some("duckduckgo.com") {
        if url.path() != "/l/" {
            // `/y.js` is an advertisement.
            return None;
        }
        let (_, to) = url.query_pairs().find(|(k, _)| k == "uddg")?;
        Url::parse(&to).ok()?
    } else {
        url
    };
    matches!(real.scheme(), "http" | "https").then(|| real.to_string())
}

/// Text of a piece of HTML: no tags, no entities, one line.
fn plain(html: &str) -> String {
    let text = match &*TAGS {
        Some(tags) => tags.replace_all(html, "").into_owned(),
        None => html.to_owned(),
    };
    decode(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest
            .find(';')
            .filter(|&end| end <= 10)
            .map(|end| &rest[1..end]);
        let decoded = entity.and_then(|e| match e {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => {
                let number = e.strip_prefix('#')?;
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (decoded, entity) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
