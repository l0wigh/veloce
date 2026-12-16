//! API `generateContent` de Gemini, en flux SSE.

use async_stream::try_stream;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Message, Reasoning, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request, http_client};

/// Marque les signatures de Gemini, qu'un autre provider ne doit pas recevoir.
pub(crate) const SIGNATURE: &str = "gemini:";

pub struct Gemini {
    client: reqwest::Client,
    per_minute: Option<u32>,
    base_url: String,
    api_key: String,
}

impl Gemini {
    /// Plafond de requêtes par minute, partagé entre les bots.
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
        })
    }
}

fn contents(messages: &[Message]) -> Vec<Value> {
    // Un résultat se rattache à son appel par le nom de l'outil.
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
                ContentPart::Text { text } if text.is_empty() => continue,
                ContentPart::Text { text } => json!({"text": text}),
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
            // La signature revient sur la partie qui la portait.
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
                // Un objet sans propriétés est omis.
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

impl Provider for Gemini {
    fn stream(&self, request: Request) -> ChunkStream {
        let url = format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, request.model
        );
        let http = self
            .client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&body(&request));
        let per_minute = self.per_minute;
        Box::pin(try_stream! {
            let response = crate::retry::send(http, &url, per_minute).await?;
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
                    if let Some(text) = part["text"].as_str().filter(|t| !t.is_empty())
                        && part["thought"] != true
                    {
                        yield Chunk::Text(text.to_owned());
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
                Err(ProviderError::Stream("connexion coupée avant la fin de la réponse".into()))?;
            }
            yield Chunk::Done { usage, stop_reason };
        })
    }
}
