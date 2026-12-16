//! API Messages d'Anthropic, avec prompt caching.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{Role, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, check_status, http_client};

const DEFAULT_MAX_TOKENS: u32 = 8192;

pub struct Anthropic {
    client: reqwest::Client,
    url: String,
    api_key: String,
}

impl Anthropic {
    pub fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));
        Ok(Self {
            client: http_client()?,
            url,
            api_key,
        })
    }
}

fn body(request: &Request) -> Value {
    // Deux points de cache : le préfixe système et le dernier message. Le second
    // met l'historique en cache, car un prompt système minimal est trop court
    // pour être mis en cache seul.
    let cache = json!({"type": "ephemeral"});
    let last = request.messages.len().saturating_sub(1);
    let messages: Vec<Value> = request
        .messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let role = match m.role {
                Role::Assistant => "assistant",
                Role::User | Role::Tool => "user",
            };
            let mut block = json!({"type": "text", "text": m.plain_text()});
            if i == last {
                block["cache_control"] = cache.clone();
            }
            json!({"role": role, "content": [block]})
        })
        .collect();
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
        "messages": messages,
        "stream": true,
    });
    if !request.system.is_empty() {
        body["system"] = json!([{"type": "text", "text": request.system, "cache_control": cache}]);
    }
    body
}

impl Provider for Anthropic {
    fn stream(&self, request: Request) -> ChunkStream {
        let http = self
            .client
            .post(&self.url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body(&request));
        Box::pin(try_stream! {
            let response = check_status(http.send().await?).await?;
            let mut events = response.bytes_stream().eventsource();
            let mut usage = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;

            while let Some(event) = events.next().await {
                let event = event.map_err(|e| ProviderError::Stream(e.to_string()))?;
                let data: Value = serde_json::from_str(&event.data)
                    .map_err(|e| ProviderError::Stream(e.to_string()))?;
                match data["type"].as_str().unwrap_or_default() {
                    "message_start" => {
                        let u = &data["message"]["usage"];
                        usage.cache_read_tokens = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                        usage.cache_write_tokens =
                            u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                        usage.input_tokens = u["input_tokens"].as_u64().unwrap_or(0)
                            + usage.cache_read_tokens
                            + usage.cache_write_tokens;
                    }
                    "content_block_delta" => {
                        if let Some(text) = data["delta"]["text"].as_str() {
                            yield Chunk::Text(text.to_owned());
                        }
                    }
                    "message_delta" => {
                        usage.output_tokens =
                            data["usage"]["output_tokens"].as_u64().unwrap_or(usage.output_tokens);
                        stop_reason = data["delta"]["stop_reason"].as_str().map(str::to_owned);
                    }
                    "message_stop" => {
                        complete = true;
                        break;
                    }
                    "error" => Err(ProviderError::Stream(data["error"].to_string()))?,
                    _ => {}
                }
            }

            if !complete {
                Err(ProviderError::Stream("connexion coupée avant la fin de la réponse".into()))?;
            }
            yield Chunk::Done { usage, stop_reason };
        })
    }
}
