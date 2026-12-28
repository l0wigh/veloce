//! The models a provider offers, to pick one from.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{ProviderError, check_status, http_client};

/// Fallback for the `claude` program, used only when it cannot announce its
/// models (missing, too old or silent). Otherwise they come from its answer to
/// `initialize` (`claude_code.rs`, `list_models`).
pub const CLAUDE_CODE_MODELS: &[&str] = &[
    "claude-opus-5-6",
    "claude-fable-5-2",
    "claude-sonnet-5-6",
    "claude-haiku-5-5",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
];

/// Fallback for `vibe-acp`, used only when it cannot announce its catalog
/// (not signed in, program missing, or nothing answered: 22/12/2026, Vibe
/// 3.2.7). Otherwise the models come from its ACP `session/new` (`vibe.rs`,
/// `list_models`).
pub const MISTRAL_VIBE_MODELS: &[&str] = &[
    "mistral-5-0-flash",
    "mistral-5-0-nano",
    "mistral-large-4-0",
    "zai-glm-5-3",
    "zai-glm-5-3-flash",
    "deepseek-v4-1-flash-1017",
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
    Ok(list_priced(api, base_url, key).await?.0)
}

/// The request of the model list, authenticated if there is a key.
pub fn models_request(
    client: &reqwest::Client,
    api: ModelApi,
    base_url: &str,
    key: Option<&str>,
) -> reqwest::RequestBuilder {
    let base = base_url.trim_end_matches('/');
    let url = match api {
        ModelApi::OpenAi => format!("{base}/models"),
        ModelApi::Anthropic => format!("{base}/v1/models?limit=1000"),
        ModelApi::Gemini => format!("{base}/models?pageSize=1000"),
    };
    let request = client.get(url);
    // The version header is wanted with or without a key.
    let request = match api {
        ModelApi::Anthropic => request.header("anthropic-version", "2023-06-01"),
        _ => request,
    };
    match (key, api) {
        (None, _) => request,
        (Some(key), ModelApi::OpenAi) => request.bearer_auth(key),
        (Some(key), ModelApi::Anthropic) => request.header("x-api-key", key),
        (Some(key), ModelApi::Gemini) => request.header("x-goog-api-key", key),
    }
}

/// The ids, and the `cost` object of the models that publish one (OpenCode),
/// to be read with [`rates`].
pub async fn list_priced(
    api: ModelApi,
    base_url: &str,
    key: Option<&str>,
) -> Result<(Vec<String>, BTreeMap<String, Value>), ProviderError> {
    let request = models_request(&http_client()?, api, base_url, key)
        .timeout(std::time::Duration::from_secs(15));
    let body: Value = check_status(request.send().await?).await?.json().await?;
    Ok((ids(api, &body), costs(&body)))
}

fn costs(body: &Value) -> BTreeMap<String, Value> {
    body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let cost = model.get("cost").filter(|c| c.is_object())?;
            Some((model["id"].as_str()?.to_owned(), cost.clone()))
        })
        .collect()
}

/// Dollars per million tokens. A None cache price is unknown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

/// An object holding no key but the `known` ones: anything else might change
/// the price.
fn only<'a>(value: &'a Value, known: &[&str]) -> Option<&'a Map<String, Value>> {
    value
        .as_object()
        .filter(|o| o.keys().all(|k| known.contains(&k.as_str())))
}

fn price(value: &Value) -> Option<f64> {
    value.as_f64().filter(|p| *p >= 0.0)
}

/// Prices of an OpenCode `cost` object for a call made at `at` (Unix seconds).
/// None as soon as something in it is not understood.
pub fn rates(cost: &Value, at: i64) -> Option<Rates> {
    only(cost, &["text", "multipliers"])?;
    let text = &cost["text"];
    only(text, &["input", "output"])?;
    let (input, output) = (&text["input"], &text["output"]);
    only(input, &["price", "cache"])?;
    only(output, &["price"])?;
    let cache_read = match input.get("cache") {
        None => None,
        Some(cache) => {
            // `write` has never been seen: its meaning is not assumed.
            only(cache, &["read", "write"])?;
            match cache.get("read") {
                None => None,
                Some(read) => Some(price(read)?),
            }
        }
    };

    let mut factor = None;
    if let Some(multipliers) = cost.get("multipliers") {
        for multiplier in multipliers.as_array()? {
            only(multiplier, &["when", "factor"])?;
            let value = price(&multiplier["factor"])?;
            // How two of them would combine is not known.
            if holds(&multiplier["when"], at)? && factor.replace(value).is_some() {
                return None;
            }
        }
    }
    let factor = factor.unwrap_or(1.0);
    Some(Rates {
        input: price(&input["price"])? * factor,
        output: price(&output["price"])? * factor,
        cache_read: cache_read.map(|p| p * factor),
        cache_write: None,
    })
}

/// Whether all the clauses of `when` are true at `at`, in UTC.
fn holds(when: &Value, at: i64) -> Option<bool> {
    let clauses = when.as_object().filter(|c| !c.is_empty())?;
    let mut all = true;
    // Every clause is read, so that an unknown one is never skipped.
    for (name, clause) in clauses {
        all &= match name.as_str() {
            "utc_days" => {
                const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
                only(clause, &["in"])?;
                // 1970-01-01 was a Thursday.
                let today = (at.div_euclid(86_400) + 3).rem_euclid(7) as usize;
                let mut found = false;
                for day in clause["in"].as_array()? {
                    let day = day.as_str()?;
                    found |= DAYS.iter().position(|d| *d == day)? == today;
                }
                found
            }
            "utc_hours" => {
                let now = at.rem_euclid(86_400) / 60;
                let bounds = only(clause, &["gte", "lt"]).filter(|b| !b.is_empty())?;
                let mut inside = true;
                for (bound, time) in bounds {
                    let (hours, minutes) = time.as_str()?.split_once(':')?;
                    let time = hours.parse::<i64>().ok()? * 60 + minutes.parse::<i64>().ok()?;
                    inside &= if bound == "gte" {
                        now >= time
                    } else {
                        now < time
                    };
                }
                inside
            }
            "any" | "all" => {
                let mut results = Vec::new();
                for inner in clause.as_array()? {
                    results.push(holds(inner, at)?);
                }
                if name == "any" {
                    results.contains(&true)
                } else {
                    !results.contains(&false)
                }
            }
            _ => return None,
        };
    }
    Some(all)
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

    /// 2026-12-16, a Wednesday, at 00:00 UTC.
    const WEDNESDAY: i64 = 1_797_379_200;
    const HOUR: i64 = 3600;

    fn cost() -> Value {
        serde_json::json!({"text": {
            "input": {"price": 3.0, "cache": {"read": 0.3}},
            "output": {"price": 15.0}
        }})
    }

    #[test]
    fn opencode_prices_without_multiplier() {
        let body = serde_json::json!({"data": [{"id": "a", "cost": cost()}, {"id": "b"}]});
        let found = costs(&body);
        assert_eq!(found.len(), 1);
        let expected = Rates {
            input: 3.0,
            output: 15.0,
            cache_read: Some(0.3),
            cache_write: None,
        };
        assert_eq!(rates(&found["a"], WEDNESDAY), Some(expected));
    }

    #[test]
    fn a_multiplier_applies_in_its_hours_and_days() {
        let mut cost = cost();
        cost["multipliers"] = serde_json::json!([{
            "when": {
                "utc_days": {"in": ["mon", "tue", "wed", "thu", "fri"]},
                "any": [
                    {"all": [{"utc_hours": {"gte": "01:00"}}, {"utc_hours": {"lt": "04:00"}}]},
                    {"all": [{"utc_hours": {"gte": "06:00"}}, {"utc_hours": {"lt": "10:00"}}]}
                ]
            },
            "factor": 2
        }]);
        let input = |at| rates(&cost, at).unwrap().input;
        assert_eq!(input(WEDNESDAY + HOUR), 6.0);
        assert_eq!(input(WEDNESDAY + 7 * HOUR), 6.0);
        assert_eq!(input(WEDNESDAY + HOUR - 1), 3.0);
        assert_eq!(input(WEDNESDAY + 4 * HOUR), 3.0);
        // Saturday, same hour.
        assert_eq!(input(WEDNESDAY + 3 * 24 * HOUR + HOUR), 3.0);
        assert_eq!(
            rates(&cost, WEDNESDAY + HOUR).unwrap().cache_read,
            Some(0.6)
        );
    }

    #[test]
    fn what_is_not_understood_has_no_price() {
        for when in [
            serde_json::json!({"utc_months": {"in": [1]}}),
            serde_json::json!({"utc_days": {"not_in": ["mon"]}}),
            serde_json::json!({"utc_days": {"in": ["monday"]}}),
            serde_json::json!({"utc_hours": {"gte": 1}}),
            // Even next to a clause that is already false.
            serde_json::json!({"utc_days": {"in": []}, "region": "eu"}),
            serde_json::json!({}),
        ] {
            let mut cost = cost();
            cost["multipliers"] = serde_json::json!([{"when": when, "factor": 2}]);
            assert_eq!(rates(&cost, WEDNESDAY), None, "{cost}");
        }
        let mut tiered = cost();
        tiered["text"]["input"]["above_200k"] = serde_json::json!(6.0);
        assert_eq!(rates(&tiered, WEDNESDAY), None);
    }
}
