//! `/chat/completions` : OpenAI, OpenRouter, Groq, Mistral, Ollama, vLLM, llama.cpp…

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{Role, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, check_status, http_client};

pub struct OpenAiCompat {
    client: reqwest::Client,
    url: String,
    api_key: Option<String>,
}

impl OpenAiCompat {
    pub fn new(base_url: &str, api_key: Option<String>) -> Result<Self, ProviderError> {
        let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
        Ok(Self {
            client: http_client()?,
            url,
            api_key,
        })
    }
}

fn body(request: &Request) -> Value {
    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    if !request.system.is_empty() {
        messages.push(json!({"role": "system", "content": request.system}));
    }
    // M0 : texte seul. Les tool calls arrivent avec la boucle agentique (M1).
    for m in &request.messages {
        let role = match m.role {
            Role::Assistant => "assistant",
            Role::User | Role::Tool => "user",
        };
        messages.push(json!({"role": role, "content": m.plain_text()}));
    }
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if let Some(max) = request.max_tokens {
        body["max_tokens"] = json!(max);
    }
    body
}

fn usage(u: &Value) -> Usage {
    Usage {
        input_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
        output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
        cache_read_tokens: u["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or(0),
        cache_write_tokens: 0,
    }
}

impl Provider for OpenAiCompat {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut http = self.client.post(&self.url).json(&body(&request));
        if let Some(key) = &self.api_key {
            http = http.bearer_auth(key);
        }
        Box::pin(try_stream! {
            let response = check_status(http.send().await?).await?;
            let mut events = response.bytes_stream().eventsource();
            let mut total = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;

            while let Some(event) = events.next().await {
                let event = event.map_err(|e| ProviderError::Stream(e.to_string()))?;
                if event.data == "[DONE]" {
                    complete = true;
                    break;
                }
                let data: Value = serde_json::from_str(&event.data)
                    .map_err(|e| ProviderError::Stream(e.to_string()))?;
                if let Some(error) = data.get("error") {
                    Err(ProviderError::Stream(error.to_string()))?;
                }
                if let Some(u) = data.get("usage").filter(|u| !u.is_null()) {
                    total = usage(u);
                }
                let choice = &data["choices"][0];
                if let Some(text) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                    yield Chunk::Text(text.to_owned());
                }
                if let Some(reason) = choice["finish_reason"].as_str() {
                    stop_reason = Some(reason.to_owned());
                }
            }

            // Certains serveurs compatibles omettent `[DONE]` après `finish_reason`.
            if !complete && stop_reason.is_none() {
                Err(ProviderError::Stream("connexion coupée avant la fin de la réponse".into()))?;
            }
            yield Chunk::Done { usage: total, stop_reason };
        })
    }
}
