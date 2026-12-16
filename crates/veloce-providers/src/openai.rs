//! `/chat/completions` : OpenAI, OpenRouter, Groq, Mistral, Ollama, vLLM, llama.cpp…

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Message, Reasoning, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

pub struct OpenAiCompat {
    client: reqwest::Client,
    per_minute: Option<u32>,
    url: String,
    api_key: Option<String>,
    /// En-tête et identifiant de conversation, exigés par certaines passerelles.
    session: Option<(String, String)>,
}

impl OpenAiCompat {
    /// Plafond de requêtes par minute, partagé entre les bots.
    pub fn with_rate_limit(mut self, per_minute: Option<u32>) -> Self {
        self.per_minute = per_minute;
        self
    }

    pub fn new(base_url: &str, api_key: Option<String>) -> Result<Self, ProviderError> {
        let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
        Ok(Self {
            client: http_client()?,
            per_minute: None,
            url,
            api_key,
            session: None,
        })
    }

    /// Envoie `header` avec un identifiant stable pour la durée de ce provider.
    pub fn with_session_header(mut self, header: String) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!("veloce-{:x}-{nanos:x}", std::process::id());
        self.session = Some((header, id));
        self
    }
}

fn body(request: &Request) -> Value {
    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    if !request.system.is_empty() {
        messages.push(json!({"role": "system", "content": request.system}));
    }
    for m in &request.messages {
        push_message(&mut messages, m);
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
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.schema,
                }})
            })
            .collect();
    }
    body
}

fn push_message(out: &mut Vec<Value>, message: &Message) {
    let mut calls = Vec::new();
    let mut reasoning = String::new();
    for part in &message.content {
        match part {
            ContentPart::ToolCall(c) => calls.push(json!({
                "id": c.id,
                "type": "function",
                "function": {"name": c.name, "arguments": c.arguments.to_string()},
            })),
            ContentPart::Reasoning(r) => reasoning.push_str(&r.text),
            ContentPart::ToolResult {
                call_id, content, ..
            } => out.push(json!({"role": "tool", "tool_call_id": call_id, "content": content})),
            ContentPart::Text { .. } => {}
        }
    }
    let role = match message.role {
        Role::Assistant => "assistant",
        Role::User => "user",
        Role::Tool => return,
    };
    let mut value = json!({"role": role, "content": message.plain_text()});
    if !calls.is_empty() {
        value["tool_calls"] = Value::Array(calls);
        // Exigé par les modèles à raisonnement entre un appel et son résultat.
        if !reasoning.is_empty() {
            value["reasoning_content"] = json!(reasoning);
        }
    }
    out.push(value);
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
        if let Some((header, id)) = &self.session {
            http = http.header(header, id);
        }
        let (url, per_minute) = (self.url.clone(), self.per_minute);
        Box::pin(try_stream! {
            let response = crate::retry::send(http, &url, per_minute).await?;
            let mut events = response.bytes_stream().eventsource();
            let mut total = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;
            let mut reasoning = String::new();
            // (id, nom, arguments) dans l'ordre des `index` du flux.
            let mut calls: BTreeMap<u64, (String, String, String)> = BTreeMap::new();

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
                if let Some(text) = choice["delta"]["reasoning_content"].as_str() {
                    reasoning.push_str(text);
                }
                for fragment in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
                    let call = calls.entry(fragment["index"].as_u64().unwrap_or(0)).or_default();
                    if let Some(id) = fragment["id"].as_str().filter(|s| !s.is_empty()) {
                        call.0 = id.to_owned();
                    }
                    if let Some(name) = fragment["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                        call.1 = name.to_owned();
                    }
                    if let Some(part) = fragment["function"]["arguments"].as_str() {
                        call.2.push_str(part);
                    }
                }
                if let Some(reason) = choice["finish_reason"].as_str() {
                    stop_reason = Some(reason.to_owned());
                }
            }

            // Certains serveurs compatibles omettent `[DONE]` après `finish_reason`.
            if !complete && stop_reason.is_none() {
                Err(ProviderError::Stream("connexion coupée avant la fin de la réponse".into()))?;
            }
            if !reasoning.is_empty() {
                yield Chunk::Reasoning(Reasoning { text: reasoning, ..Reasoning::default() });
            }
            for (index, (id, name, arguments)) in calls {
                let id = if id.is_empty() { format!("call_{index}") } else { id };
                yield Chunk::ToolCall(ToolCall { id, name, arguments: parse_arguments(arguments) });
            }
            yield Chunk::Done { usage: total, stop_reason };
        })
    }
}
