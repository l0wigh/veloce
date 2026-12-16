//! The reasoning level on servers that may refuse it: the request is tried as
//! asked, then in a weaker form, last without the setting. A refusal never
//! reaches the user as an error, only as one warning.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use reqwest::{RequestBuilder, Response};
use serde_json::Value;
use veloce_proto::Effort;

use crate::ProviderError;

/// One way of sending the request.
pub(crate) struct Attempt {
    /// Model and setting, to remember what was refused.
    key: String,
    body: Value,
    /// Set when this is not what was asked.
    warning: Option<String>,
}

impl Attempt {
    /// The request without any reasoning setting and nothing to report.
    pub(crate) fn plain(body: Value) -> Self {
        Self {
            key: String::new(),
            body,
            warning: None,
        }
    }

    /// `setting` as asked.
    pub(crate) fn exact(model: &str, setting: &str, body: Value) -> Self {
        Self {
            key: format!("{model} {setting}"),
            body,
            warning: None,
        }
    }

    /// `setting` (shown as `used`) in place of the level `asked`.
    pub(crate) fn adjusted(
        model: &str,
        setting: &str,
        body: Value,
        asked: Effort,
        used: &str,
    ) -> Self {
        let warning = veloce_i18n::t!(
            "reasoning_openai.adjusted",
            model = model,
            level = asked.as_str(),
            used = used
        );
        Self {
            warning: Some(warning.to_string()),
            ..Self::exact(model, setting, body)
        }
    }

    /// The last resort: the model's own default in place of `asked`.
    pub(crate) fn dropped(model: &str, body: Value, asked: Effort) -> Self {
        let warning = veloce_i18n::t!(
            "reasoning_openai.unsupported",
            model = model,
            level = asked.as_str()
        );
        Self {
            warning: Some(warning.to_string()),
            ..Self::plain(body)
        }
    }
}

/// What a provider instance learned: the refused settings, and whether the user
/// was already told.
#[derive(Clone, Default)]
pub(crate) struct Fallback(Arc<State>);

#[derive(Default)]
struct State {
    warned: AtomicBool,
    refused: Mutex<HashSet<String>>,
}

/// Whether an error is about the reasoning setting, as worded by the servers
/// ("reasoning_effort", "does not support thinking", "Budget 0 … thinking mode").
fn about_reasoning(body: &str) -> bool {
    let body = body.to_lowercase();
    ["reasoning", "think", "effort"]
        .iter()
        .any(|word| body.contains(word))
}

impl Fallback {
    /// Sends the first of `attempts` that the server accepts, and returns the
    /// warning to pass on. `http` has no body yet; `attempts` is not empty.
    pub(crate) async fn send(
        &self,
        http: RequestBuilder,
        url: &str,
        per_minute: Option<u32>,
        attempts: Vec<Attempt>,
    ) -> Result<(Response, Option<String>), ProviderError> {
        let mut rejected = Vec::new();
        let mut attempts = attempts.into_iter().peekable();
        loop {
            let attempt = attempts.next().expect("the last attempt returns");
            let last = attempts.peek().is_none();
            if !last && self.refused().contains(&attempt.key) {
                continue;
            }
            let request = http
                .try_clone()
                .expect("a request without a body")
                .json(&attempt.body);
            match crate::retry::send(request, url, per_minute).await {
                Err(ProviderError::Status {
                    status: 400 | 422,
                    body,
                }) if !last && about_reasoning(&body) => rejected.push(attempt.key),
                result => {
                    let response = result?;
                    // Only now is it sure that the setting was the problem.
                    self.refused().extend(rejected);
                    let warning = attempt
                        .warning
                        .filter(|_| !self.0.warned.swap(true, Ordering::Relaxed));
                    return Ok((response, warning));
                }
            }
        }
    }

    fn refused(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.0
            .refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
