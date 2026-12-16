//! The models a provider offers, to pick one from.

use serde_json::Value;

use crate::{ProviderError, check_status, http_client};

/// The `claude` program has no listing command: these are the current models.
pub const CLAUDE_CODE_MODELS: &[&str] = &[
    "claude-fable-5-2",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelApi {
    OpenAi,
    Anthropic,
    Gemini,
}

/// Ids from the `/models` endpoint, sorted.
pub async fn list_models(
    api: ModelApi,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ProviderError> {
    let base = base_url.trim_end_matches('/');
    let url = match api {
        ModelApi::OpenAi => format!("{base}/models"),
        ModelApi::Anthropic => format!("{base}/v1/models?limit=1000"),
        ModelApi::Gemini => format!("{base}/models?pageSize=1000"),
    };
    let mut request = http_client()?
        .get(url)
        .timeout(std::time::Duration::from_secs(15));
    if let Some(key) = key {
        request = match api {
            ModelApi::OpenAi => request.bearer_auth(key),
            ModelApi::Anthropic => request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            ModelApi::Gemini => request.header("x-goog-api-key", key),
        };
    }
    let body: Value = check_status(request.send().await?).await?.json().await?;
    Ok(ids(api, &body))
}

fn ids(api: ModelApi, body: &Value) -> Vec<String> {
    let (list, field) = match api {
        ModelApi::Gemini => (&body["models"], "name"),
        _ => (&body["data"], "id"),
    };
    let mut ids: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model[field].as_str())
        .map(|id| id.trim_start_matches("models/").to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ids_of_each_api() {
        let openai = serde_json::json!({"data": [{"id": "b"}, {"id": "a"}, {"id": "a"}]});
        assert_eq!(ids(ModelApi::OpenAi, &openai), ["a", "b"]);
        let gemini = serde_json::json!({"models": [{"name": "models/gemini-x"}]});
        assert_eq!(ids(ModelApi::Gemini, &gemini), ["gemini-x"]);
        assert!(ids(ModelApi::Anthropic, &serde_json::json!({})).is_empty());
    }
}
