//! Anthropic Messages API, with prompt caching.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Reasoning, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

const DEFAULT_MAX_TOKENS: u32 = 8192;

pub struct Anthropic {
    client: reqwest::Client,
    per_minute: Option<u32>,
    url: String,
    api_key: String,
    /// Conversation header and identifier, for gateways.
    pub(crate) session: Option<(String, String)>,
}

impl Anthropic {
    /// Cap on requests per minute, shared between the bots.
    pub fn with_rate_limit(mut self, per_minute: Option<u32>) -> Self {
        self.per_minute = per_minute;
        self
    }

    pub fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));
        Ok(Self {
            client: http_client()?,
            per_minute: None,
            url,
            api_key,
            session: None,
        })
    }

    /// For gateways that serve this API at `{base_url}/messages`.
    pub(crate) fn with_endpoint(mut self, base_url: &str) -> Self {
        self.url = format!("{}/messages", base_url.trim_end_matches('/'));
        self
    }
}

fn body(request: &Request) -> Value {
    // Two cache points: the system prefix and the last message. The second one
    // caches the history, since a minimal system prompt is too short to be
    // cached on its own.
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
            let mut blocks: Vec<Value> = m.content.iter().filter_map(block).collect();
            if i == last
                && let Some(block) = blocks.last_mut()
            {
                block["cache_control"] = cache.clone();
            }
            json!({"role": role, "content": blocks})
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
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(
                |t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}),
            )
            .collect();
    }
    body
}

fn block(part: &ContentPart) -> Option<Value> {
    Some(match part {
        ContentPart::Text { text } if text.is_empty() => return None,
        ContentPart::Text { text } => json!({"type": "text", "text": text}),
        ContentPart::ToolCall(c) => {
            // The API requires an object, even if the model produced invalid JSON.
            let input = if c.arguments.is_object() {
                c.arguments.clone()
            } else {
                json!({})
            };
            json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input})
        }
        ContentPart::Reasoning(r) => match (&r.redacted, &r.signature) {
            (Some(data), _) => json!({"type": "redacted_thinking", "data": data}),
            (None, Some(signature)) if !signature.starts_with(crate::gemini::SIGNATURE) => {
                json!({"type": "thinking", "thinking": r.text, "signature": signature})
            }
            // Reasoning coming from another kind of provider.
            _ => return None,
        },
        ContentPart::ToolResult {
            call_id,
            content,
            is_error,
        } => json!({"type": "tool_result", "tool_use_id": call_id,
                    "content": content, "is_error": is_error}),
    })
}

impl Provider for Anthropic {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut http = self
            .client
            .post(&self.url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body(&request));
        if let Some((header, id)) = &self.session {
            http = http.header(header, request.session.as_deref().unwrap_or(id.as_str()));
        }
        let (url, per_minute) = (self.url.clone(), self.per_minute);
        Box::pin(try_stream! {
            let response = crate::retry::send(http, &url, per_minute).await?;
            let mut events = response.bytes_stream().eventsource();
            let mut usage = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;
            let mut call: Option<(String, String, String)> = None;
            let mut thinking: Option<Reasoning> = None;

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
                    "content_block_start" => {
                        let start = &data["content_block"];
                        let field = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
                        match start["type"].as_str() {
                            Some("tool_use") => call = Some((field("id"), field("name"), String::new())),
                            Some("thinking") => thinking = Some(Reasoning::default()),
                            Some("redacted_thinking") => {
                                thinking = Some(Reasoning { redacted: Some(field("data")), ..Reasoning::default() });
                            }
                            _ => {}
                        }
                    }
                    "content_block_delta" => {
                        let delta = &data["delta"];
                        if let Some(text) = delta["text"].as_str() {
                            yield Chunk::Text(text.to_owned());
                        }
                        if let (Some(c), Some(part)) = (call.as_mut(), delta["partial_json"].as_str()) {
                            c.2.push_str(part);
                        }
                        if let Some(t) = thinking.as_mut() {
                            if let Some(text) = delta["thinking"].as_str() {
                                t.text.push_str(text);
                            }
                            if let Some(signature) = delta["signature"].as_str() {
                                t.signature.get_or_insert_default().push_str(signature);
                            }
                        }
                    }
                    "content_block_stop" => {
                        if let Some((id, name, raw)) = call.take() {
                            yield Chunk::ToolCall(ToolCall { id, name, arguments: parse_arguments(raw) });
                        }
                        if let Some(reasoning) = thinking.take() {
                            yield Chunk::Reasoning(reasoning);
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
                Err(ProviderError::Truncated)?;
            }
            yield Chunk::Done { usage, stop_reason };
        })
    }
}
