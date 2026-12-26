//! OpenAI `/responses`. Stateless (`store: false`): the whole history is sent
//! each time, and reasoning is shown but not kept.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Effort, Message, Role, ToolCall, Usage};

use crate::openai::effort_value;
use crate::reasoning::{Attempt, Fallback};
use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

pub(crate) struct Responses {
    client: reqwest::Client,
    pub(crate) per_minute: Option<u32>,
    url: String,
    api_key: String,
    reasoning: Fallback,
    pub(crate) session: Option<(String, String)>,
}

impl Responses {
    pub(crate) fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        Ok(Self {
            client: http_client()?,
            per_minute: None,
            url: format!("{}/responses", base_url.trim_end_matches('/')),
            api_key,
            reasoning: Fallback::default(),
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

/// `reasoning.effort`, with summaries so that there is something to show while
/// the model thinks. They need a verified organization at OpenAI, hence the
/// attempt without them.
fn attempts(request: &Request) -> Vec<Attempt> {
    let plain = body(request);
    let Some(effort) = request.reasoning else {
        return vec![Attempt::plain(plain)];
    };
    let with = |value: &str, summary: bool| {
        let mut body = plain.clone();
        body["reasoning"] = json!({"effort": value});
        if summary {
            body["reasoning"]["summary"] = json!("auto");
        }
        body
    };
    let model = &request.model;
    let value = effort_value(effort);
    let mut attempts = Vec::new();
    if effort != Effort::Off {
        let setting = format!("{value} summary");
        attempts.push(Attempt::exact(model, &setting, with(value, true)));
    }
    attempts.push(Attempt::exact(model, value, with(value, false)));
    if effort == Effort::Max {
        attempts.push(Attempt::adjusted(
            model,
            "high",
            with("high", false),
            effort,
            "high",
        ));
    }
    attempts.push(Attempt::dropped(model, plain, effort));
    attempts
}

/// What the user wrote and attached, as an input item.
fn typed(message: &Message) -> Option<Value> {
    let content = crate::user_content(
        message,
        |text| json!({"type": "input_text", "text": text}),
        |url| json!({"type": "input_image", "image_url": url}),
    )?;
    Some(json!({"role": "user", "content": content}))
}

fn push_items(out: &mut Vec<Value>, message: &Message) {
    match message.role {
        Role::User => out.extend(typed(message)),
        Role::Assistant => {
            let text = message.plain_text();
            if !text.is_empty() {
                out.push(json!({"role": "assistant", "content": text}));
            }
        }
        Role::Tool => {}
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
            ContentPart::Text { .. }
            | ContentPart::Image { .. }
            | ContentPart::File(_)
            | ContentPart::Answer { .. }
            | ContentPart::Replies { .. }
            | ContentPart::GoalNudge(_)
            | ContentPart::Spoken
            | ContentPart::Reasoning(_) => {}
        }
    }
    // Sent by the user while the tools ran: after their results.
    if message.role == Role::Tool {
        out.extend(typed(message));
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
        let attempts = attempts(&request);
        let fallback = self.reasoning.clone();
        let mut http = self.client.post(&self.url).bearer_auth(&self.api_key);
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
            let mut calls = Vec::new();
            let mut thought = false;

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
                    "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                        if let Some(text) = data["delta"].as_str().filter(|t| !t.is_empty()) {
                            thought = true;
                            yield Chunk::ReasoningDelta(text.to_owned());
                        }
                    }
                    // Keeps the successive summaries apart.
                    "response.reasoning_summary_part.added" if thought => {
                        yield Chunk::ReasoningDelta("\n\n".into());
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
        super::push_items(&mut out, &message);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[1],
            serde_json::json!({"role": "user", "content": "one\ntwo"})
        );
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
        let image = |url: &str| serde_json::json!({"type": "input_image", "image_url": url});
        let text = |t: &str| serde_json::json!({"type": "input_text", "text": t});
        let input = &super::body(&request())["input"];
        assert_eq!(
            input[0],
            serde_json::json!({"role": "user", "content":
                [text("look"), image("data:image/png;base64,QUJD")]})
        );
        assert_eq!(input[2]["type"], "function_call_output");
        assert_eq!(
            input[3],
            serde_json::json!({"role": "user", "content":
                [text("and this"), image("data:image/png;base64,REVG")]})
        );
        assert_eq!(
            input[4],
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
        let items = body["input"].as_array().unwrap();
        let roles: Vec<&Value> = items.iter().map(|m| &m["role"]).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        told(&items[2]["content"]);
        assert_eq!(items[1]["content"], json!("waiting"));
    }
}
