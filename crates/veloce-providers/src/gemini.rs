//! Gemini `generateContent` API, as an SSE stream.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Effort, Message, Reasoning, Role, ToolCall, Usage};

use crate::reasoning::{Attempt, Fallback};
use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client};

/// Marks Gemini signatures, which another provider must not receive.
pub(crate) const SIGNATURE: &str = "gemini:";

pub struct Gemini {
    client: reqwest::Client,
    per_minute: Option<u32>,
    base_url: String,
    api_key: String,
    reasoning: Fallback,
}

impl Gemini {
    /// Cap on requests per minute, shared between the bots.
    pub fn with_rate_limit(mut self, per_minute: Option<u32>) -> Self {
        self.per_minute = per_minute;
        self
    }

    pub fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        Ok(Self {
            client: http_client()?,
            per_minute: None,
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key,
            reasoning: Fallback::default(),
        })
    }
}

fn contents(messages: &[Message]) -> Vec<Value> {
    // A result is tied to its call by the tool name.
    let mut names = std::collections::HashMap::new();
    let mut contents = Vec::new();
    for message in messages {
        let role = match message.role {
            Role::Assistant => "model",
            Role::User | Role::Tool => "user",
        };
        let mut signature = None;
        let mut parts = Vec::new();
        for part in &message.content {
            let mut value = match part {
                ContentPart::File(_) => continue,
                ContentPart::Text { text } if text.is_empty() => continue,
                ContentPart::Text { text } => json!({"text": text}),
                ContentPart::Answer { .. }
                | ContentPart::Replies { .. }
                | ContentPart::GoalNudge(_)
                | ContentPart::Spoken => {
                    json!({"text": crate::answer_of(part).unwrap_or_default()})
                }
                ContentPart::Image {
                    media_type,
                    data: Some(data),
                    ..
                } => json!({"inlineData": {"mimeType": media_type, "data": data}}),
                ContentPart::Image { name, .. } => json!({"text": format!("[image: {name}]")}),
                ContentPart::Reasoning(r) => {
                    signature = r
                        .signature
                        .as_deref()
                        .and_then(|s| s.strip_prefix(SIGNATURE));
                    continue;
                }
                ContentPart::ToolCall(call) => {
                    names.insert(call.id.clone(), call.name.clone());
                    let args = if call.arguments.is_object() {
                        call.arguments.clone()
                    } else {
                        json!({})
                    };
                    json!({"functionCall": {"name": call.name, "args": args}})
                }
                ContentPart::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => {
                    let key = if *is_error { "error" } else { "result" };
                    let name = names.get(call_id).cloned().unwrap_or_default();
                    json!({"functionResponse": {"name": name, "response": {key: content}}})
                }
            };
            // The signature goes back on the part that carried it.
            if let Some(signature) = signature.take() {
                value["thoughtSignature"] = json!(signature);
            }
            parts.push(value);
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
    contents
}

fn body(request: &Request) -> Value {
    let mut body = json!({"contents": contents(&request.messages)});
    if !request.system.is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": request.system}]});
    }
    if let Some(max) = request.max_tokens {
        body["generationConfig"] = json!({"maxOutputTokens": max});
    }
    if !request.tools.is_empty() {
        let declarations: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                let mut d = json!({"name": t.name, "description": t.description});
                // An object without properties is omitted.
                if t.schema["properties"]
                    .as_object()
                    .is_some_and(|p| !p.is_empty())
                {
                    d["parametersJsonSchema"] = t.schema.clone();
                }
                d
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": declarations}]);
    }
    body
}

/// `thinkingConfig`: a token budget for the 2.5 models, a level for the later
/// ones (and for the `-latest` aliases, which point to them).
fn attempts(request: &Request) -> Vec<Attempt> {
    let plain = body(request);
    let Some(effort) = request.reasoning else {
        return vec![Attempt::plain(plain)];
    };
    let with = |mut thinking: Value| {
        // Thought summaries, to show while the model thinks.
        if effort != Effort::Off {
            thinking["includeThoughts"] = json!(true);
        }
        let mut body = plain.clone();
        body["generationConfig"]["thinkingConfig"] = thinking;
        body
    };
    let model = request.model.as_str();
    let budget = |tokens: u32| with(json!({"thinkingBudget": tokens}));
    let level = |name: &str| with(json!({"thinkingLevel": name}));
    let exact_level = |name: &str| Attempt::exact(model, name, level(name));
    let other_level = |name: &str| Attempt::adjusted(model, name, level(name), effort, name);

    let pro = model.contains("pro");
    let mut attempts = if model.contains("2.5") {
        match (effort, pro) {
            // The 2.5 Pro models cannot stop thinking; 128 is their minimum.
            (Effort::Off, true) => {
                vec![Attempt::adjusted(
                    model,
                    "128",
                    budget(128),
                    effort,
                    "128 tokens",
                )]
            }
            _ => {
                let tokens = match effort {
                    Effort::Off => 0,
                    Effort::Low => 1024,
                    Effort::Medium => 8192,
                    Effort::High => 16384,
                    Effort::Max if pro => 32768,
                    Effort::Max => 24576,
                };
                vec![Attempt::exact(model, &tokens.to_string(), budget(tokens))]
            }
        }
    } else {
        match effort {
            // Thinking cannot be turned off: the lowest level of the model.
            Effort::Off if pro => vec![other_level("low")],
            Effort::Off => vec![other_level("minimal"), other_level("low")],
            Effort::Low => vec![exact_level("low")],
            Effort::Medium => vec![exact_level("medium"), other_level("high")],
            Effort::High => vec![exact_level("high")],
            // `xhigh` appeared with Gemini 4; `high` is the top before it.
            Effort::Max if model.contains("gemini-4") => {
                vec![exact_level("xhigh"), exact_level("high")]
            }
            Effort::Max => vec![exact_level("high")],
        }
    };
    attempts.push(Attempt::dropped(model, plain, effort));
    attempts
}

impl Provider for Gemini {
    fn stream(&self, request: Request) -> ChunkStream {
        let url = format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, request.model
        );
        let attempts = attempts(&request);
        let fallback = self.reasoning.clone();
        let http = self
            .client
            .post(&url)
            .header("x-goog-api-key", &self.api_key);
        let per_minute = self.per_minute;
        Box::pin(try_stream! {
            let (response, warning) = fallback.send(http, &url, per_minute, attempts).await?;
            if let Some(warning) = warning {
                yield Chunk::Warning(warning);
            }
            let mut events = response.bytes_stream().eventsource();
            let mut usage = Usage::default();
            let mut stop_reason = None;
            let mut calls = 0;

            while let Some(event) = events.next().await {
                let event = event.map_err(|e| ProviderError::Stream(e.to_string()))?;
                let data: Value = serde_json::from_str(&event.data)
                    .map_err(|e| ProviderError::Stream(e.to_string()))?;
                if let Some(error) = data.get("error") {
                    Err(ProviderError::Stream(error.to_string()))?;
                }
                let u = &data["usageMetadata"];
                if u.is_object() {
                    let count = |k: &str| u[k].as_u64().unwrap_or(0);
                    usage.input_tokens = count("promptTokenCount");
                    usage.cache_read_tokens = count("cachedContentTokenCount");
                    usage.output_tokens = count("candidatesTokenCount") + count("thoughtsTokenCount");
                }
                let candidate = &data["candidates"][0];
                for part in candidate["content"]["parts"].as_array().into_iter().flatten() {
                    if let Some(signature) = part["thoughtSignature"].as_str() {
                        let signature = Some(format!("{SIGNATURE}{signature}"));
                        yield Chunk::Reasoning(Reasoning { signature, ..Reasoning::default() });
                    }
                    if let Some(text) = part["text"].as_str().filter(|t| !t.is_empty()) {
                        yield if part["thought"] == true {
                            Chunk::ReasoningDelta(text.to_owned())
                        } else {
                            Chunk::Text(text.to_owned())
                        };
                    }
                    if let Some(call) = part.get("functionCall") {
                        calls += 1;
                        let id = call["id"].as_str().map_or_else(|| format!("call_{calls}"), str::to_owned);
                        let name = call["name"].as_str().unwrap_or_default().to_owned();
                        let arguments = call.get("args").cloned().unwrap_or_else(|| json!({}));
                        yield Chunk::ToolCall(ToolCall { id, name, arguments });
                    }
                }
                if let Some(reason) = candidate["finishReason"].as_str() {
                    stop_reason = Some(reason.to_owned());
                }
            }

            if stop_reason.is_none() {
                Err(ProviderError::Truncated)?;
            }
            yield Chunk::Done { usage, stop_reason };
        })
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

    #[test]
    fn images_as_sent() {
        let png =
            |data: &str| serde_json::json!({"inlineData": {"mimeType": "image/png", "data": data}});
        let contents = super::contents(&sample());
        assert_eq!(contents[0]["parts"][1], png("QUJD"));
        assert_eq!(contents[2]["parts"][2], png("REVG"));
        assert_eq!(
            contents[3]["parts"][0],
            serde_json::json!({"text": "[image: a.png]"})
        );
    }
}

#[cfg(test)]
mod answer_tests {
    use serde_json::{Value, json};
    use veloce_proto::{ContentPart, Message, Role};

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
        let contents = super::contents(&answered());
        let roles: Vec<&Value> = contents.iter().map(|m| &m["role"]).collect();
        assert_eq!(roles, ["user", "model", "user"]);
        told(&contents[2]["parts"][0]["text"]);
        assert_eq!(contents[1]["parts"][0], json!({"text": "waiting"}));
    }
}
