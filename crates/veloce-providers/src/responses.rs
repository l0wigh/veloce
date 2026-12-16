//! OpenAI `/responses`. Stateless (`store: false`): the whole history is sent
//! each time, and reasoning is not kept.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Message, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

pub(crate) struct Responses {
    client: reqwest::Client,
    pub(crate) per_minute: Option<u32>,
    url: String,
    api_key: String,
    pub(crate) session: Option<(String, String)>,
}

impl Responses {
    pub(crate) fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        Ok(Self {
            client: http_client()?,
            per_minute: None,
            url: format!("{}/responses", base_url.trim_end_matches('/')),
            api_key,
            session: None,
        })
    }
}

fn body(request: &Request) -> Value {
    let mut input = Vec::new();
    for m in &request.messages {
        push_items(&mut input, m);
    }
    let mut body = json!({
        "model": request.model,
        "input": input,
        "stream": true,
        "store": false,
    });
    if !request.system.is_empty() {
        body["instructions"] = json!(request.system);
    }
    if let Some(max) = request.max_tokens {
        body["max_output_tokens"] = json!(max);
    }
    if !request.tools.is_empty() {
        // Strict by default in this API, which our schemas do not satisfy.
        body["tools"] = request
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "name": t.name, "description": t.description,
                       "parameters": t.schema, "strict": false})
            })
            .collect();
    }
    body
}

fn push_items(out: &mut Vec<Value>, message: &Message) {
    let role = match message.role {
        Role::Assistant => Some("assistant"),
        Role::User => Some("user"),
        Role::Tool => None,
    };
    let text = message.plain_text();
    if let Some(role) = role
        && !text.is_empty()
    {
        out.push(json!({"role": role, "content": text}));
    }
    for part in &message.content {
        match part {
            ContentPart::ToolCall(c) => out.push(json!({
                "type": "function_call",
                "call_id": c.id,
                "name": c.name,
                "arguments": c.arguments.to_string(),
            })),
            ContentPart::ToolResult {
                call_id, content, ..
            } => out.push(json!({"type": "function_call_output", "call_id": call_id,
                                 "output": content})),
            ContentPart::Text { .. } | ContentPart::Reasoning(_) => {}
        }
    }
}

fn usage(u: &Value) -> Usage {
    Usage {
        input_tokens: u["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: u["output_tokens"].as_u64().unwrap_or(0),
        cache_read_tokens: u["input_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or(0),
        cache_write_tokens: 0,
    }
}

impl Provider for Responses {
    fn stream(&self, request: Request) -> ChunkStream {
        let mut http = self
            .client
            .post(&self.url)
            .bearer_auth(&self.api_key)
            .json(&body(&request));
        if let Some((header, id)) = &self.session {
            http = http.header(header, request.session.as_deref().unwrap_or(id.as_str()));
        }
        let (url, per_minute) = (self.url.clone(), self.per_minute);
        Box::pin(try_stream! {
            let response = crate::retry::send(http, &url, per_minute).await?;
            let mut events = response.bytes_stream().eventsource();
            let mut total = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;
            let mut calls = Vec::new();

            while let Some(event) = events.next().await {
                let event = event.map_err(|e| ProviderError::Stream(e.to_string()))?;
                if event.data == "[DONE]" {
                    break;
                }
                let data: Value = serde_json::from_str(&event.data)
                    .map_err(|e| ProviderError::Stream(e.to_string()))?;
                if let Some(error) = data.get("error").filter(|e| !e.is_null()) {
                    Err(ProviderError::Stream(error.to_string()))?;
                }
                match data["type"].as_str().unwrap_or_default() {
                    "response.output_text.delta" | "response.refusal.delta" => {
                        if let Some(text) = data["delta"].as_str().filter(|t| !t.is_empty()) {
                            yield Chunk::Text(text.to_owned());
                        }
                    }
                    "response.output_item.done" if data["item"]["type"] == "function_call" => {
                        let field =
                            |name: &str| data["item"][name].as_str().unwrap_or_default().to_owned();
                        calls.push(ToolCall {
                            id: field("call_id"),
                            name: field("name"),
                            arguments: parse_arguments(field("arguments")),
                        });
                    }
                    kind @ ("response.completed" | "response.incomplete") => {
                        let response = &data["response"];
                        total = usage(&response["usage"]);
                        stop_reason = response["incomplete_details"]["reason"]
                            .as_str()
                            .or_else(|| kind.strip_prefix("response."))
                            .map(str::to_owned);
                        complete = true;
                        break;
                    }
                    "response.failed" => {
                        Err(ProviderError::Stream(data["response"]["error"].to_string()))?;
                    }
                    "error" => Err(ProviderError::Stream(data.to_string()))?,
                    _ => {}
                }
            }

            if !complete {
                Err(ProviderError::Truncated)?;
            }
            for call in calls {
                yield Chunk::ToolCall(call);
            }
            yield Chunk::Done { usage: total, stop_reason };
        })
    }
}
