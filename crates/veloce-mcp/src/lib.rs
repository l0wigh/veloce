//! Client of MCP servers (stdio, or streamable HTTP): starts them when a turn
//! needs them, shares one process per `(server, folder)`, stops it when idle,
//! and offers their tools as [`veloce_tools::Tool`]s named `mcp__<server>__<tool>`.
//!
//! Nothing here depends on the configuration of Veloce: the caller turns a
//! `[mcp.<name>]` table into a [`ServerSpec`]. Nothing here decides what is
//! allowed either: a tool only declares its [`Access::External`].

mod manager;
mod names;
mod oauth;
mod output;
mod tool;

pub use manager::{DESCRIPTION_MAX, Listing, Manager, Options, Status};
pub use names::{NAME_MAX, model_name, name_all};
pub use oauth::{OAuthSpec, OAuthState, Pending, Revocation};
pub use output::{OMITTED, render};
pub use tool::McpTool;

use std::collections::BTreeMap;
use std::time::Duration;

use globset::Glob;

/// Longest wait for a tool call by default.
pub const TIMEOUT_DEFAULT: Duration = Duration::from_secs(120);
/// Bytes given to the model by default.
pub const OUTPUT_DEFAULT: usize = 16_000;

/// How to reach a server: a program to run (stdio), or, with `url`, a
/// streamable HTTP endpoint (then `command`, `args`, `env` and `env_from` are
/// not used).
#[derive(Debug, Clone, PartialEq)]
pub struct ServerSpec {
    /// Name in the configuration (`[a-z0-9-]`, no `__`).
    pub name: String,
    pub command: String,
    /// Address of an HTTP server: `https`, or `http` for this machine only.
    pub url: Option<String>,
    /// Name of the variable that holds the bearer token of an HTTP server.
    /// The value is never kept in the spec, nor shown.
    pub bearer_env: Option<String>,
    /// Sign-in by OAuth (instead of `bearer_env`).
    pub oauth: Option<OAuthSpec>,
    pub args: Vec<String>,
    /// Values that are not secret.
    pub env: BTreeMap<String, String>,
    /// Names of the variables passed on from Veloce's environment. They are the
    /// only ones, with `env`: the program starts with nothing else.
    pub env_from: Vec<String>,
    /// For one tool call.
    pub timeout: Duration,
    pub max_output: usize,
    /// Globs on the names the server gives. Empty: every tool.
    pub allow_tools: Vec<String>,
    /// Globs on the names the server gives. Wins over `allow_tools`.
    pub deny_tools: Vec<String>,
}

impl ServerSpec {
    pub fn new(name: &str, command: &str) -> Self {
        Self {
            name: name.into(),
            command: command.into(),
            url: None,
            bearer_env: None,
            oauth: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            env_from: Vec::new(),
            timeout: TIMEOUT_DEFAULT,
            max_output: OUTPUT_DEFAULT,
            allow_tools: Vec::new(),
            deny_tools: Vec::new(),
        }
    }

    /// A streamable HTTP server.
    pub fn http(name: &str, url: &str) -> Self {
        let mut spec = Self::new(name, "");
        spec.url = Some(url.into());
        spec
    }

    /// Whether the server's tool `original` may be offered.
    pub(crate) fn lets_through(&self, matchers: &Filters, original: &str) -> bool {
        (self.allow_tools.is_empty() || matchers.allow.is_match(original))
            && !matchers.deny.is_match(original)
    }

    pub(crate) fn filters(&self) -> Result<Filters, String> {
        Ok(Filters {
            allow: set(&self.allow_tools)?,
            deny: set(&self.deny_tools)?,
        })
    }
}

pub(crate) struct Filters {
    allow: globset::GlobSet,
    deny: globset::GlobSet,
}

/// `http` is only for this machine: anywhere else the token and the answers
/// would travel in clear.
pub fn check_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|_| "the address is not valid".to_string())?;
    match (parsed.scheme(), parsed.host()) {
        ("https", Some(_)) => Ok(()),
        ("http", Some(host)) => {
            let local = match host {
                url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
                url::Host::Ipv4(ip) => ip.is_loopback(),
                url::Host::Ipv6(ip) => ip.is_loopback(),
            };
            if local {
                Ok(())
            } else {
                Err("http is only accepted for localhost: use https".to_string())
            }
        }
        _ => Err("the address must be https://…".to_string()),
    }
}

/// Checks the globs of `allow_tools` / `deny_tools`.
pub fn check_globs(patterns: &[String]) -> Result<(), String> {
    set(patterns).map(|_| ())
}

fn set(patterns: &[String]) -> Result<globset::GlobSet, String> {
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in patterns {
        let glob = Glob::new(pattern).map_err(|e| format!("glob `{pattern}`: {e}"))?;
        builder.add(glob);
    }
    builder.build().map_err(|e| e.to_string())
}

/// Whether `error`, or a cause of it, is the server refusing the credentials
/// (HTTP 401). The type of the library is looked for first; the text is the
/// last resort, and `401` only counts as a word of its own: `:4010` is a port.
/// What the server answers to a request never counts, whatever its words: it
/// let the credentials in.
pub(crate) fn is_refusal(error: &(dyn std::error::Error + 'static)) -> bool {
    use rmcp::transport::auth::AuthError;
    use rmcp::transport::streamable_http_client::StreamableHttpError;
    type Http = StreamableHttpError<reqwest::Error>;
    let mut current = Some(error);
    while let Some(e) = current {
        if let Some(rmcp::ServiceError::McpError(_)) = e.downcast_ref() {
            return false;
        }
        if let Some(http) = e.downcast_ref::<Http>()
            && matches!(
                http,
                Http::AuthRequired(_)
                    | Http::Auth(
                        AuthError::AuthorizationRequired | AuthError::TokenRefreshRejected(_)
                    )
            )
        {
            return true;
        }
        current = e.source();
    }
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        text = format!("{text}: {inner}");
        source = inner.source();
    }
    text_says_401(&text)
}

/// `401` as a word of its own ("HTTP 401", "(401)", "status 401"), not inside
/// a port (`:4010`), an address or a longer number.
pub(crate) fn text_says_401(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("auth required") || lower.contains("unauthorized") {
        return true;
    }
    lower.match_indices("401").any(|(at, _)| {
        let before = lower[..at].chars().next_back();
        let after = lower[at + 3..].chars().next();

        let ok_before = before.is_none_or(|c| c.is_whitespace() || c == '(');
        let ok_after = after
            .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, ':' | '.' | '/' | '-' | '_')));
        ok_before && ok_after
    })
}

/// An error of the client as one line fit for the human and the model. For an
/// HTTP server a refused token is named as such; the token itself never
/// appears (the library does not put it in its errors, and nothing here does).
pub(crate) fn http_error(spec: &ServerSpec, error: &(dyn std::error::Error + 'static)) -> String {
    if spec.url.is_some() && is_refusal(error) {
        if spec.oauth.is_some() {
            return RECONNECT.to_string();
        }
        return match &spec.bearer_env {
            Some(name) => format!("the server refused the token (401): check {name}"),
            None => "the server asks for a token (401): set `bearer_env`".to_string(),
        };
    }
    error.to_string()
}

/// What the model is told when the sign-in of an OAuth server is no longer
/// valid: no insisting.
pub const RECONNECT: &str =
    "this MCP server needs a new sign-in; the human must reconnect it in Settings. Do not retry";

#[cfg(test)]
mod tests {
    use super::*;

    fn http(bearer: Option<&str>) -> ServerSpec {
        let mut spec = ServerSpec::http("docs", "https://mcp.example.com/mcp");
        spec.bearer_env = bearer.map(Into::into);
        spec
    }

    fn io(text: &str) -> std::io::Error {
        std::io::Error::other(text.to_string())
    }

    #[test]
    fn a_port_or_a_number_that_contains_401_is_not_a_refusal() {
        for text in [
            "connection refused: 127.0.0.1:4010",
            "error sending request for url (http://localhost:4010/mcp)",
            "tcp connect error: host:401/mcp",
            "request 14012 failed",
            "id 1401 not found",
            "address 10.0.4.401",
            "x-401-y",
        ] {
            assert!(!text_says_401(text), "{text}");
            let error = http_error(&http(Some("DOCS_TOKEN")), &io(text));
            assert_eq!(error, text, "the error is given as it is");
        }
    }

    #[test]
    fn a_401_standing_alone_is_a_refusal() {
        for text in [
            "HTTP 401",
            "status 401",
            "unexpected status code (401)",
            "401",
            "got 401 from the server",
            "401 Unauthorized",
            "Auth required",
        ] {
            assert!(text_says_401(text), "{text}");
        }
        let error = http_error(&http(Some("DOCS_TOKEN")), &io("HTTP 401"));
        assert!(
            error.contains("401") && error.contains("DOCS_TOKEN"),
            "{error}"
        );
        let error = http_error(&http(None), &io("HTTP 401"));
        assert!(error.contains("bearer_env"), "{error}");
    }

    #[test]
    fn the_type_of_the_library_is_enough() {
        use rmcp::transport::auth::AuthError;
        use rmcp::transport::streamable_http_client::{AuthRequiredError, StreamableHttpError};
        type Error = StreamableHttpError<reqwest::Error>;
        // Nothing of the text says 401: the variant does.
        let refused = Error::AuthRequired(AuthRequiredError::new(String::new()));
        assert!(is_refusal(&refused));
        assert!(is_refusal(&Error::Auth(AuthError::AuthorizationRequired)));
        assert!(!is_refusal(&Error::SessionExpired));
        // Behind another error, through `source()`.
        #[derive(Debug)]
        struct Wrapped(Error);
        impl std::fmt::Display for Wrapped {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "wrapped")
            }
        }
        impl std::error::Error for Wrapped {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        assert!(is_refusal(&Wrapped(Error::Auth(
            AuthError::AuthorizationRequired
        ))));
        let mut oauth = http(None);
        oauth.oauth = Some(OAuthSpec::default());
        assert_eq!(http_error(&oauth, &refused), RECONNECT);
    }
}
