//! `provider.check_key`: is a key good, before it is stored; and
//! `provider.local`: the local providers that run with at least one model.

use std::time::Duration;

use anyhow::{Context as _, Result};
use reqwest::{StatusCode, Url, redirect};
use serde_json::Value;
use veloce_core::Config;
use veloce_core::config::ProviderKind;
use veloce_i18n::t;
use veloce_proto::{KeyCheck, KeyVerdict, LocalProvider};
use veloce_providers::{ModelApi, models_request};

use super::rpc::{Client, Outcome, Params, reply, unknown};
use crate::setup;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["provider.check_key", "provider.local"];

/// The defaults of `Config::models`, for the providers declared without address.
const ANTHROPIC_URL: &str = "https://api.anthropic.com";
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
const KEY_TIMEOUT: Duration = Duration::from_secs(15);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest answer read: the longest known list of models is about 1 MB.
const MAX_BODY: usize = 8 * 1024 * 1024;
/// Longest `detail`, in characters.
const DETAIL: usize = 200;

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let config = || client.server.hub.team().config();
    match method {
        "provider.check_key" => {
            let (provider, key) = (p.text("provider")?, p.text("key")?);
            reply(check_key(&config()?, provider, key, KEY_TIMEOUT).await?)
        }
        "provider.local" => reply(local(&config()?, LOCAL_TIMEOUT).await),
        _ => unknown(method),
    }
}

/// Neither stores the key nor reads the stored one.
async fn check_key(
    config: &Config,
    provider: &str,
    key: &str,
    limit: Duration,
) -> Result<KeyCheck> {
    setup::known(config, provider)?;
    let declared = &config.providers[provider];
    let var = declared
        .api_key_env
        .as_deref()
        .with_context(|| t!("setup.key.not_needed", provider = provider))?;
    let key = setup::check_key(var, key.trim())?;
    let (api, default) = match declared.kind {
        ProviderKind::OpenAi | ProviderKind::OpencodeZen => (ModelApi::OpenAi, None),
        ProviderKind::Anthropic => (ModelApi::Anthropic, Some(ANTHROPIC_URL)),
        ProviderKind::Gemini => (ModelApi::Gemini, Some(GEMINI_URL)),
        ProviderKind::ClaudeCode | ProviderKind::MistralVibe | ProviderKind::Mock => {
            return Ok(verdict(KeyVerdict::Unknown, None));
        }
    };
    let base = declared
        .base_url
        .as_deref()
        .or(default)
        .with_context(|| t!("setup.provider.bad_url"))?;
    let client = guarded_client(limit)?;
    // OpenRouter lists its models to anyone, but says what a key is.
    let request = if is_openrouter(base) {
        client
            .get(format!("{}/key", base.trim_end_matches('/')))
            .bearer_auth(key)
    } else {
        models_request(&client, api, base, Some(key))
    };
    let checked = match request.send().await {
        Ok(response) => judge(api, response, key).await,
        Err(error) => return Ok(unreached(error, key)),
    };
    if checked.verdict != KeyVerdict::Valid || is_openrouter(base) {
        return Ok(checked);
    }
    // A list that answers without the key proves nothing about it.
    Ok(
        match models_request(&client, api, base, None).send().await {
            Ok(response) if response.status().is_success() => verdict(KeyVerdict::Unknown, None),
            // Refused without the key: the key is what opened it. Gemini says 403 or 400.
            Ok(response)
                if matches!(response.status().as_u16(), 401 | 403)
                    || (api == ModelApi::Gemini
                        && response.status() == StatusCode::BAD_REQUEST) =>
            {
                checked
            }
            Ok(response) => verdict(KeyVerdict::Unknown, Some(status(response.status()))),
            Err(error) => unreached(error, key),
        },
    )
}

fn is_openrouter(base: &str) -> bool {
    Url::parse(base).is_ok_and(|u| u.scheme() == "https" && u.host_str() == Some("openrouter.ai"))
}

/// Follows a redirection within its origin only: reqwest drops `Authorization`
/// on the way to another host, not the key headers of Anthropic and Gemini.
fn guarded_client(limit: Duration) -> Result<reqwest::Client> {
    let same_origin = redirect::Policy::custom(|attempt| {
        let first = attempt.previous().first().map(Url::origin);
        if attempt.previous().len() <= 5 && first == Some(attempt.url().origin()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    Ok(reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .redirect(same_origin)
        .referer(false)
        .timeout(limit)
        .build()?)
}

/// The body, unless it is cut or longer than `MAX_BODY`.
async fn read(mut response: reqwest::Response) -> Option<String> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_BODY {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(String::from_utf8_lossy(&body).into_owned())
}

async fn judge(api: ModelApi, response: reqwest::Response, key: &str) -> KeyCheck {
    let code = response.status();
    let body = read(response).await.unwrap_or_default();
    let found = if code.is_success() {
        // A page that answers 200 to anything is not a list of models.
        return match serde_json::from_str::<Value>(&body) {
            Ok(value) if value["data"].is_object() || value["data"].is_array() => {
                verdict(KeyVerdict::Valid, None)
            }
            Ok(value) if value["models"].is_array() => verdict(KeyVerdict::Valid, None),
            _ => verdict(KeyVerdict::Unknown, Some(status(code))),
        };
    } else if code == StatusCode::UNAUTHORIZED && !body.contains("Missing scopes")
        || (api == ModelApi::Gemini
            && code == StatusCode::BAD_REQUEST
            && body.contains("API_KEY_INVALID"))
    {
        KeyVerdict::Refused
    } else if code.is_server_error() {
        KeyVerdict::Unreachable
    } else {
        // 403 included: a good key may be refused the list alone (restricted
        // keys of OpenAI) and still call the models.
        KeyVerdict::Unknown
    };
    let said = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let text = format!("{} {said}", status(code));
    verdict(found, Some(masked(&text, key)))
}

fn verdict(verdict: KeyVerdict, detail: Option<String>) -> KeyCheck {
    KeyCheck { verdict, detail }
}

fn status(code: StatusCode) -> String {
    format!("HTTP {}", code.as_u16())
}

fn unreached(error: reqwest::Error, key: &str) -> KeyCheck {
    let text = error.without_url().to_string();
    verdict(KeyVerdict::Unreachable, Some(masked(&text, key)))
}

/// Without the key, however the provider quotes it, then cut.
fn masked(text: &str, key: &str) -> String {
    let text = text.replace(key, "***");
    // A part of it, such as `sk-abc...wxyz`, is not kept either.
    let parts: Vec<&str> = [key.get(..6), key.get(key.len().saturating_sub(4)..)]
        .into_iter()
        .flatten()
        .collect();
    let words = text.split_whitespace().map(|word| {
        let quoted = key.len() >= 8 && parts.iter().any(|part| word.contains(part));
        if quoted { "***" } else { word }
    });
    let text = words.collect::<Vec<_>>().join(" ");
    text.chars().take(DETAIL).collect()
}

/// Asked now, never from the cache of the model lists.
async fn local(config: &Config, limit: Duration) -> Vec<LocalProvider> {
    let Some(base) = config
        .providers
        .get("ollama")
        .filter(|p| p.kind == ProviderKind::OpenAi && p.api_key_env.is_none())
        .and_then(|p| p.base_url.as_deref())
    else {
        return Vec::new();
    };
    let models = tokio::time::timeout(limit, local_models(base, limit))
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    if models.is_empty() {
        return Vec::new();
    }
    vec![LocalProvider {
        provider: "ollama".into(),
        models,
    }]
}

async fn local_models(base: &str, limit: Duration) -> Option<Vec<String>> {
    let client = guarded_client(limit).ok()?;
    let response = models_request(&client, ModelApi::OpenAi, base, None)
        .send()
        .await
        .ok()?;
    let body = read(response.error_for_status().ok()?).await?;
    let body: Value = serde_json::from_str(&body).ok()?;
    let mut models: Vec<String> = body["data"]
        .as_array()?
        .iter()
        .filter_map(|model| model["id"].as_str().map(str::to_owned))
        .collect();
    models.sort();
    models.dedup();
    // Ollama says in `/api/tags` which models can converse; a version that
    // does not say keeps them all.
    let root = base.trim_end_matches('/').trim_end_matches("/v1");
    if let Ok(response) = client.get(format!("{root}/api/tags")).send().await
        && let Some(tags) = read(response).await
        && let Ok(tags) = serde_json::from_str::<Value>(&tags)
    {
        let mute: Vec<&str> = tags["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| {
                m["capabilities"]
                    .as_array()
                    .is_some_and(|c| !c.is_empty() && c.iter().all(|c| c != "completion"))
            })
            .filter_map(|m| m["name"].as_str())
            .collect();
        models.retain(|model| !mute.contains(&model.as_str()));
    }
    Some(models)
}

#[cfg(test)]
#[path = "provider_check_tests.rs"]
mod tests;
