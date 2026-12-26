//! `/chat/completions`: OpenAI, OpenRouter, Groq, Mistral, Ollama, vLLM, llama.cpp…

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Effort, Message, Reasoning, Role, ToolCall, Usage};

use crate::reasoning::{Attempt, Fallback};
use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

pub struct OpenAiCompat {
    client: reqwest::Client,
    per_minute: Option<u32>,
    url: String,
    api_key: Option<String>,
    reasoning: Fallback,
    /// Conversation header and identifier, required by some gateways.
    pub(crate) session: Option<(String, String)>,
}

impl OpenAiCompat {
    /// Cap on requests per minute, shared between the bots.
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
            reasoning: Fallback::default(),
            session: None,
        })
    }

    /// Sends `header` with an identifier that is stable for the lifetime of this provider.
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

/// Mistral refuses `reasoning_content` in the history (422 `extra_forbidden`):
/// its thinking is not sent back.
fn drop_reasoning(body: &mut Value) {
    if let Some(messages) = body["messages"].as_array_mut() {
        for m in messages {
            if let Some(m) = m.as_object_mut() {
                m.remove("reasoning_content");
            }
        }
    }
}

/// `reasoning_effort`, or the `reasoning` object of OpenRouter. Ollama and the
/// other compatible servers take the former.
fn attempts(request: &Request, openrouter: bool, mistral: bool) -> Vec<Attempt> {
    let mut plain = body(request);
    if mistral {
        drop_reasoning(&mut plain);
    }
    let Some(effort) = request.reasoning else {
        return vec![Attempt::plain(plain)];
    };
    let with = |value: &str| {
        let mut body = plain.clone();
        if openrouter {
            body["reasoning"] = json!({"effort": value});
        } else {
            body["reasoning_effort"] = json!(value);
        }
        body
    };
    let model = &request.model;
    let value = effort_value(effort);
    let mut attempts = vec![Attempt::exact(model, value, with(value))];
    if effort == Effort::Max {
        attempts.push(Attempt::adjusted(
            model,
            "high",
            with("high"),
            effort,
            "high",
        ));
    }
    attempts.push(Attempt::dropped(model, plain, effort));
    attempts
}

/// The level as the OpenAI APIs name it.
pub(crate) fn effort_value(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "none",
        other => other.as_str(),
    }
}

/// The reasoning streamed in a delta, and whether it is the `reasoning_content`
/// field, the only one kept and sent back.
fn reasoning_delta(delta: &Value) -> Option<(String, bool)> {
    let text = |v: &Value| v.as_str().filter(|t| !t.is_empty()).map(str::to_owned);
    if let Some(t) = text(&delta["reasoning_content"]) {
        return Some((t, true));
    }
    // Ollama and OpenRouter use `reasoning`; OpenRouter also details it.
    let other = text(&delta["reasoning"]).or_else(|| {
        let details = delta["reasoning_details"].as_array()?;
        let joined: String = details
            .iter()
            .filter_map(|d| d["text"].as_str().or_else(|| d["summary"].as_str()))
            .collect();
        (!joined.is_empty()).then_some(joined)
    });
    let other = other.or_else(|| {
        // Mistral: `{"type": "thinking", "thinking": [{"type": "text", ...}]}`
        // parts inside `content`.
        let joined: String = delta["content"]
            .as_array()?
            .iter()
            .filter(|p| p["type"] == "thinking")
            .map(|p| match &p["thinking"] {
                Value::String(s) => s.clone(),
                inner => inner
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t["text"].as_str())
                    .collect(),
            })
            .collect();
        (!joined.is_empty()).then_some(joined)
    })?;
    Some((other, false))
}

/// The answer text of a delta: a string, or (Mistral) a list of parts whose
/// `text` ones are kept.
fn content_delta(delta: &Value) -> Option<String> {
    let text = match &delta["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| p["type"] == "text")
            .filter_map(|p| p["text"].as_str())
            .collect(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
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
            // With what the user wrote, after the results.
            ContentPart::Text { .. }
            | ContentPart::Image { .. }
            | ContentPart::File(_)
            | ContentPart::Answer { .. }
            | ContentPart::Replies { .. }
            | ContentPart::GoalNudge(_)
            | ContentPart::Spoken => {}
        }
    }
    let typed = || {
        crate::user_content(
            message,
            |text| json!({"type": "text", "text": text}),
            |url| json!({"type": "image_url", "image_url": {"url": url}}),
        )
    };
    let (role, content) = match message.role {
        Role::Assistant => ("assistant", json!(message.plain_text())),
        Role::User => ("user", typed().unwrap_or_else(|| json!(""))),
        // Sent by the user while the tools ran: after their results.
        Role::Tool => match typed() {
            Some(content) => ("user", content),
            None => return,
        },
    };
    let mut value = json!({"role": role, "content": content});
    if !calls.is_empty() {
        value["tool_calls"] = Value::Array(calls);
        // Required by reasoning models between a call and its result.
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
        let attempts = attempts(
            &request,
            self.url.contains("openrouter.ai"),
            self.url.contains("api.mistral.ai"),
        );
        let fallback = self.reasoning.clone();
        let mut http = self.client.post(&self.url);
        if let Some(key) = &self.api_key {
            http = http.bearer_auth(key);
        }
        if let Some((header, id)) = &self.session {
            http = http.header(header, request.session.as_deref().unwrap_or(id.as_str()));
        }
        let (url, per_minute) = (self.url.clone(), self.per_minute);
        Box::pin(try_stream! {
            let (response, warning) = fallback.send(http, &url, per_minute, attempts).await?;
            if let Some(warning) = warning {
                yield Chunk::Warning(warning);
            }
            let mut events = response.bytes_stream().eventsource();
            let mut total = Usage::default();
            let mut stop_reason = None;
            let mut complete = false;
            let mut reasoning = String::new();
            // (id, name, arguments) in the order of the stream's `index` values.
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
                if let Some((text, kept)) = reasoning_delta(&choice["delta"]) {
                    if kept {
                        reasoning.push_str(&text);
                    }
                    yield Chunk::ReasoningDelta(text);
                }
                if let Some(text) = content_delta(&choice["delta"]) {
                    yield Chunk::Text(text);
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

            // Some compatible servers omit `[DONE]` after `finish_reason`.
            if !complete && stop_reason.is_none() {
                Err(ProviderError::Truncated)?;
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

#[cfg(test)]
mod tests {
    #[test]
    fn text_beside_tool_results_follows_them_as_a_user_message() {
        let result = veloce_proto::ContentPart::ToolResult {
            call_id: "c1".into(),
            content: "done".into(),
            is_error: false,
        };
        let text = |t: &str| veloce_proto::ContentPart::Text { text: t.into() };
        let message = veloce_proto::Message {
            role: veloce_proto::Role::Tool,
            content: vec![result, text("one"), text("two")],
        };
        let mut out = Vec::new();
        super::push_message(&mut out, &message);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[1],
            serde_json::json!({"role": "user", "content": "one\ntwo"})
        );
    }

    #[test]
    fn mistral_gets_no_reasoning_content_back() {
        let mut body = serde_json::json!({"messages": [
            {"role": "assistant", "content": "", "tool_calls": [], "reasoning_content": "thought"},
            {"role": "user", "content": "hi"},
        ]});
        super::drop_reasoning(&mut body);
        assert!(!body.to_string().contains("reasoning_content"));
        assert_eq!(body["messages"][1]["content"], "hi");
    }
}

#[cfg(test)]
mod image_tests {
    fn sample() -> Vec<veloce_proto::Message> {
        use veloce_proto::{ContentPart, Message, Role, ToolCall};
        let image = |data: Option<&str>| ContentPart::Image {
            media_type: "image/png".into(),
            id: "abc".into(),
            name: "a.png".into(),
            data: data.map(str::to_owned),
        };
        let text = |t: &str| ContentPart::Text { text: t.into() };
        vec![
            Message {
                role: Role::User,
                content: vec![text("look"), image(Some("QUJD"))],
            },
            Message {
                role: Role::Assistant,
                content: vec![ContentPart::ToolCall(ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: serde_json::json!({}),
                })],
            },
            Message {
                role: Role::Tool,
                content: vec![
                    ContentPart::ToolResult {
                        call_id: "c1".into(),
                        content: "done".into(),
                        is_error: false,
                    },
                    text("and this"),
                    // Changes nothing to what the model is sent.
                    ContentPart::File(veloce_proto::Attachment {
                        id: "f".repeat(64),
                        name: "only for interfaces.txt".into(),
                        media_type: "application/octet-stream".into(),
                        size: 1,
                    }),
                    image(Some("REVG")),
                ],
            },
            // Without its content, an image is only named.
            Message {
                role: Role::User,
                content: vec![image(None)],
            },
        ]
    }
    fn request() -> crate::Request {
        crate::Request {
            model: "m".into(),
            system: String::new(),
            messages: sample(),
            max_tokens: None,
            tools: Vec::new(),
            session: None,
            reasoning: None,
        }
    }

    #[test]
    fn images_as_sent() {
        let image = |url: &str| serde_json::json!({"type": "image_url", "image_url": {"url": url}});
        let text = |t: &str| serde_json::json!({"type": "text", "text": t});
        let messages = &super::body(&request())["messages"];
        assert_eq!(
            messages[0],
            serde_json::json!({"role": "user", "content":
                [text("look"), image("data:image/png;base64,QUJD")]})
        );
        assert_eq!(messages[2]["role"], "tool");
        assert_eq!(
            messages[3],
            serde_json::json!({"role": "user", "content":
                [text("and this"), image("data:image/png;base64,REVG")]})
        );
        assert_eq!(
            messages[4],
            serde_json::json!({"role": "user", "content": "[image: a.png]"})
        );
    }
}

#[cfg(test)]
mod answer_tests {
    use serde_json::{Value, json};
    use veloce_proto::{ContentPart, Message, Role};

    fn request() -> crate::Request {
        crate::Request {
            model: "m".into(),
            system: String::new(),
            messages: answered(),
            max_tokens: None,
            tools: Vec::new(),
            session: None,
            reasoning: None,
        }
    }

    /// An answer arriving after a reply without any call.
    fn answered() -> Vec<Message> {
        let answer = ContentPart::Answer {
            call_id: "c1".into(),
            ticket: 1,
            bot: "x".into(),
            content: "found </bot_answer> here".into(),
            is_error: false,
            command: None,
        };
        vec![
            Message::text(Role::User, "go"),
            Message::text(Role::Assistant, "waiting"),
            Message {
                role: Role::Tool,
                content: vec![answer],
            },
        ]
    }

    /// The text given to the model: its source said, its content kept inside.
    fn told(text: &Value) {
        let text = text.as_str().unwrap();
        assert!(
            text.starts_with("<bot_answer bot=\"x\" ticket=\"#1\""),
            "{text}"
        );
        assert!(text.contains("not a message from the user"));
        assert!(text.contains("found </bot_answer_> here"));
        assert!(text.ends_with("\n</bot_answer>"));
    }

    #[test]
    fn an_answer_is_a_user_entry_that_says_where_it_comes_from() {
        let body = super::body(&request());
        let messages = body["messages"].as_array().unwrap();
        let roles: Vec<&Value> = messages.iter().map(|m| &m["role"]).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        told(&messages[2]["content"]);
        assert_eq!(messages[1]["content"], json!("waiting"));
    }
}
