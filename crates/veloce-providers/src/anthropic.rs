//! Anthropic Messages API, with prompt caching.

use std::sync::atomic::{AtomicBool, Ordering};

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Effort, Reasoning, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client, parse_arguments};

const DEFAULT_MAX_TOKENS: u32 = 8192;

pub struct Anthropic {
    client: reqwest::Client,
    per_minute: Option<u32>,
    url: String,
    api_key: String,
    /// Conversation header and identifier, for gateways.
    pub(crate) session: Option<(String, String)>,
    /// Whether a reasoning level that could not be applied was already told.
    warned: AtomicBool,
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
            warned: AtomicBool::new(false),
        })
    }

    /// For gateways that serve this API at `{base_url}/messages`.
    pub(crate) fn with_endpoint(mut self, base_url: &str) -> Self {
        self.url = format!("{}/messages", base_url.trim_end_matches('/'));
        self
    }
}

/// What a Claude model accepts to control its reasoning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Thinking {
    /// Adaptive thinking and effort; thinking cannot be turned off.
    Always,
    /// Adaptive thinking and effort; thinking can be disabled.
    Adaptive,
    /// The same, but only the API can disable it, not `claude` (Haiku 5.5).
    AdaptiveApiOff,
    /// Sonnet 5.5: "off" is `between_tools`, which `claude` cannot ask for.
    BetweenTools,
    /// A thinking budget, and effort up to "high" (Opus 4.5).
    BudgetAndEffort,
    /// A thinking budget only.
    Budget,
}

/// From a model identifier, whatever its prefix or date. None: not a Claude
/// model known to reason.
pub(crate) fn thinking_of(model: &str) -> Option<Thinking> {
    let name = &model[model.find("claude-")? + "claude-".len()..];
    let mut family = "";
    let mut version = Vec::new();
    for token in name.split(['-', '.', '@', ':', '[']) {
        match token.parse::<u32>() {
            // Longer numbers are dates.
            Ok(number) if token.len() <= 2 => version.push(number),
            Ok(_) => break,
            Err(_) if family.is_empty() => family = token,
            Err(_) => break,
        }
    }
    if matches!(family, "fable" | "mythos") {
        return Some(Thinking::Always);
    }
    let version = (*version.first()?, version.get(1).copied().unwrap_or(0));
    Some(match (family, version) {
        ("sonnet", (3, 7)) => Thinking::Budget,
        (_, (..4, _)) => return None,
        ("opus", (4, ..5)) => Thinking::Budget,
        ("opus", (4, 5)) => Thinking::BudgetAndEffort,
        ("opus", (4, _) | (5, 0)) => Thinking::Adaptive,
        ("sonnet", (4, ..6)) | ("haiku", (4, _)) => Thinking::Budget,
        ("sonnet", (4, _) | (5, 0)) => Thinking::Adaptive,
        ("sonnet", (5, 5)) => Thinking::BetweenTools,
        ("haiku", (5, 5)) => Thinking::AdaptiveApiOff,
        // Newer than what is known: the choice that is never refused.
        _ => Thinking::Always,
    })
}

/// Thinking budget of a level, at most `limit`; None under the API minimum.
pub(crate) fn budget(level: Effort, limit: u32) -> Option<u32> {
    let wanted = match level {
        Effort::Off => return None,
        Effort::Low => 2048,
        Effort::Medium => 8192,
        Effort::High => 16_384,
        Effort::Max => 32_768,
    };
    Some(wanted.min(limit)).filter(|b| *b >= 1024)
}

/// Warnings about a level that is not applied as asked.
pub(crate) fn unsupported(model: &str, level: Effort) -> String {
    veloce_i18n::t!(
        "providers.reasoning_unsupported",
        model = model,
        level = level.as_str()
    )
}

pub(crate) fn lowest(model: &str) -> String {
    veloce_i18n::t!("providers.reasoning_lowest", model = model)
}

pub(crate) fn capped(model: &str, level: Effort, used: &str) -> String {
    veloce_i18n::t!(
        "providers.reasoning_capped",
        model = model,
        level = level.as_str(),
        used = used
    )
}

/// Adds the reasoning level of `request` to `body`. Returns what to tell the
/// user when it cannot be applied as asked.
fn reason(body: &mut Value, request: &Request) -> Option<String> {
    let level = request.reasoning?;
    let model = request.model.as_str();
    let Some(thinking) = thinking_of(model) else {
        return Some(unsupported(model, level));
    };
    // The summary of the reasoning: recent models return no text without it.
    let display = "summarized";
    if level == Effort::Off {
        match thinking {
            Thinking::Always => {
                body["output_config"] = json!({"effort": "low"});
                return Some(lowest(model));
            }
            Thinking::Adaptive | Thinking::AdaptiveApiOff => {
                body["thinking"] = json!({"type": "disabled"});
            }
            Thinking::BetweenTools => body["thinking"] = json!({"type": "between_tools"}),
            // Off unless asked for.
            Thinking::BudgetAndEffort | Thinking::Budget => {}
        }
        return None;
    }
    if !matches!(thinking, Thinking::BudgetAndEffort | Thinking::Budget) {
        body["thinking"] = json!({"type": "adaptive", "display": display});
        body["output_config"] = json!({"effort": level.as_str()});
        // Thinking counts in `max_tokens`: leave room for the answer.
        if request.max_tokens.is_none() {
            body["max_tokens"] = json!(match level {
                Effort::High => 32_768,
                Effort::Max => 65_536,
                _ => 16_384,
            });
        }
        return None;
    }
    let mut warning = None;
    if thinking == Thinking::BudgetAndEffort {
        let effort = level.min(Effort::High);
        body["output_config"] = json!({"effort": effort.as_str()});
        if effort != level {
            warning = Some(capped(model, level, effort.as_str()));
        }
    }
    // Opus 4.0 and 4.1 stop at 32 000 output tokens, the others at 64 000.
    let cap = if thinking == Thinking::Budget && model.contains("opus") {
        32_000
    } else {
        64_000
    };
    // A limit set by the caller is kept, and half of it left to the answer.
    let limit = match request.max_tokens {
        Some(max) => max / 2,
        None => cap - DEFAULT_MAX_TOKENS,
    };
    let Some(budget) = budget(level, limit) else {
        return Some(unsupported(model, level));
    };
    body["thinking"] = json!({"type": "enabled", "budget_tokens": budget, "display": display});
    if request.max_tokens.is_none() {
        body["max_tokens"] = json!(budget + DEFAULT_MAX_TOKENS);
    }
    warning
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
        // The API refuses a text without anything but white space.
        ContentPart::Text { text } if text.trim().is_empty() => return None,
        // For interfaces: the line before it is what the model reads.
        ContentPart::File(_) => return None,
        ContentPart::Text { text } => json!({"type": "text", "text": text}),
        ContentPart::Answer { .. }
        | ContentPart::Replies { .. }
        | ContentPart::GoalNudge(_)
        | ContentPart::Spoken => {
            json!({"type": "text", "text": crate::answer_of(part)?})
        }
        ContentPart::Image {
            media_type,
            data: Some(data),
            ..
        } => json!({"type": "image", "source":
            {"type": "base64", "media_type": media_type, "data": data}}),
        ContentPart::Image { name, .. } => {
            json!({"type": "text", "text": format!("[image: {name}]")})
        }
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
        let mut body = body(&request);
        let warning =
            reason(&mut body, &request).filter(|_| !self.warned.swap(true, Ordering::Relaxed));
        let mut http = self
            .client
            .post(&self.url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body);
        if let Some((header, id)) = &self.session {
            http = http.header(header, request.session.as_deref().unwrap_or(id.as_str()));
        }
        let (url, per_minute) = (self.url.clone(), self.per_minute);
        Box::pin(try_stream! {
            if let Some(warning) = warning {
                yield Chunk::Warning(warning);
            }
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
                            // Empty when the model keeps its reasoning to itself.
                            if let Some(text) = delta["thinking"].as_str().filter(|t| !t.is_empty()) {
                                t.text.push_str(text);
                                yield Chunk::ReasoningDelta(text.to_owned());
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
        let messages = &super::body(&request())["messages"];
        let png = |data: &str| {
            serde_json::json!({"type": "image", "source":
                {"type": "base64", "media_type": "image/png", "data": data}})
        };
        assert_eq!(messages[0]["content"][1], png("QUJD"));
        assert_eq!(messages[2]["content"][0]["type"], "tool_result");
        assert_eq!(messages[2]["content"][2], png("REVG"));
        assert_eq!(messages[3]["content"][0]["text"], "[image: a.png]");
    }
}

#[cfg(test)]
mod blank_tests {
    use veloce_proto::{ContentPart, Message, Role};

    /// The API refuses a text made of white space only.
    #[test]
    fn a_blank_text_is_not_sent() {
        let text = |t: &str| ContentPart::Text { text: t.into() };
        let request = crate::Request {
            model: "m".into(),
            system: String::new(),
            messages: vec![Message {
                role: Role::Assistant,
                content: vec![text("\n\n"), text(" kept ")],
            }],
            max_tokens: None,
            tools: Vec::new(),
            session: None,
            reasoning: None,
        };
        let content = &super::body(&request)["messages"][0]["content"];
        assert_eq!(content.as_array().unwrap().len(), 1);
        assert_eq!(content[0]["text"], " kept ");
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
    fn the_replies_of_the_human_are_their_words() {
        let replies = ContentPart::Replies {
            call_id: "c1".into(),
            replies: Vec::new(),
            text: "Answers to your questions:\n\n1. Format?\nCSV".into(),
        };
        let mut r = request();
        r.messages = vec![
            Message::text(Role::User, "go"),
            Message {
                role: Role::User,
                content: vec![replies],
            },
        ];
        let body = super::body(&r);
        let last = body["messages"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["role"], json!("user"));
        assert_eq!(
            last["content"][0]["text"],
            json!("Answers to your questions:\n\n1. Format?\nCSV")
        );
    }

    #[test]
    fn an_answer_is_a_user_entry_that_says_where_it_comes_from() {
        let body = super::body(&request());
        let messages = body["messages"].as_array().unwrap();
        let roles: Vec<&Value> = messages.iter().map(|m| &m["role"]).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        told(&messages[2]["content"][0]["text"]);
        assert_eq!(messages[2]["content"][0]["type"], json!("text"));
    }
}
