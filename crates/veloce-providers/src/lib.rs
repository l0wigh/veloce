//! Inference adapters. Unified internal format, streaming end to end.

mod anthropic;
mod claude_code;
mod claude_mcp;
mod gemini;
mod imitation;
mod mock;
mod models;
mod openai;
mod opencode;
mod quotas;
mod reasoning;
mod responses;
mod retry;
mod vibe;

pub use anthropic::Anthropic;
pub use claude_code::{
    CLAUDE_HIDDEN_ENV, ClaudeCode, ClaudeError, TOOL_WAIT, die_with_us,
    list_models as list_claude_models, this_program,
};
pub use gemini::Gemini;
pub use mock::MockProvider;
pub use models::{
    CLAUDE_CODE_MODELS, MISTRAL_VIBE_MODELS, ModelApi, Rates, list_models, list_priced,
    models_request, rates,
};
pub use openai::OpenAiCompat;
pub use opencode::OpencodeZen;
pub use quotas::QuotaCache;
use responses::Responses;
pub use veloce_proto::Allowance;
pub use vibe::{
    MistralVibe, VIBE_HIDDEN_ENV, VibeError, default_home as vibe_home,
    list_models as list_vibe_models, prepare_home as vibe_prepare_home,
};

use futures::stream::BoxStream;
pub use veloce_proto::ToolDef;
use veloce_proto::{Effort, Message, Reasoning, ToolCall, Usage};

#[derive(Debug, Clone)]
pub struct Request {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
    pub tools: Vec<ToolDef>,
    /// Conversation identifier sent in the session header, when the provider
    /// has one. Absent, the provider's identifier for the process is used.
    pub session: Option<String>,
    /// How hard the model should think; absent, the model's own default.
    /// A provider that cannot apply it sends `Chunk::Warning` once.
    pub reasoning: Option<Effort>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Chunk {
    Text(String),
    /// Piece of the reasoning, to show as it arrives; never kept.
    ReasoningDelta(String),
    /// The whole reasoning block, kept in the history.
    Reasoning(Reasoning),
    /// Problem that does not interrupt the answer.
    Warning(String),
    ToolCall(ToolCall),
    /// The model wrote a call as text, which ran nothing. That text, and all it
    /// wrote after it, was left out.
    Imitated,
    /// Always the last item of a successful stream.
    Done {
        usage: Usage,
        stop_reason: Option<String>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("{}", veloce_i18n::t!("providers.http", error = .0))]
    Http(#[from] reqwest::Error),
    #[error("{}", veloce_i18n::t!("providers.status", status = .status, body = .body))]
    Status { status: u16, body: String },
    #[error("{}", veloce_i18n::t!("providers.stream", error = .0))]
    Stream(String),
    /// The connection closed before the response was complete.
    #[error("{}", veloce_i18n::t!("providers.stream", error = veloce_i18n::t!("providers.truncated")))]
    Truncated,
    #[error(transparent)]
    Claude(#[from] ClaudeError),
    #[error(transparent)]
    Vibe(#[from] VibeError),
}

pub type ChunkStream = BoxStream<'static, Result<Chunk, ProviderError>>;

pub trait Provider: Send + Sync {
    fn stream(&self, request: Request) -> ChunkStream;

    /// The turn that made these tool calls is over: no result will come for
    /// those still without one, and what was kept for them can be released.
    fn end_turn(&self, _call_ids: &[String]) {}

    /// The program behind keeps and trims its own context: nothing is to be
    /// removed from what it is sent.
    fn manages_context(&self) -> bool {
        false
    }
}

pub(crate) fn http_client() -> Result<reqwest::Client, ProviderError> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(300))
        .build()?)
}

/// How a model reads the answer of a bot, where it has no form of its own: the
/// content cannot close the element, to pass for the words of the user.
pub(crate) fn answer_text(bot: &str, ticket: u32, content: &str, is_error: bool) -> String {
    let content = content.replace("</bot_answer", "</bot_answer_");
    format!(
        "<bot_answer bot=\"{bot}\" ticket=\"#{ticket}\" error=\"{is_error}\">\n\
         This is the reply of bot {bot} to your ask #{ticket}, not a message from the user.\n\
         {content}\n</bot_answer>"
    )
}

/// What the model reads of the result of a command it did not wait for.
fn job_text(ticket: u32, content: &str, is_error: bool) -> String {
    let content = content.replace("</job_result", "</job_result_");
    format!(
        "<job_result ticket=\"#{ticket}\" error=\"{is_error}\">\n\
         This is the output of your background command #{ticket}, not a message from the user.\n\
         {content}\n</job_result>"
    )
}

/// The text of a part that came after the result of its call.
pub(crate) fn answer_of(part: &veloce_proto::ContentPart) -> Option<String> {
    match part {
        veloce_proto::ContentPart::Answer {
            bot,
            ticket,
            content,
            is_error,
            command,
            ..
        } => Some(match command {
            Some(_) => job_text(*ticket, content, *is_error),
            None => answer_text(bot, *ticket, content, *is_error),
        }),
        // The human's replies to `ask_user`: their words, as the server wrote them.
        veloce_proto::ContentPart::Replies { text, .. } => Some(text.clone()),
        // The line that starts a turn of a goal, as the server wrote it.
        veloce_proto::ContentPart::GoalNudge(nudge) => Some(nudge.text.clone()),
        veloce_proto::ContentPart::Spoken => Some(veloce_proto::SPOKEN.to_owned()),
        _ => None,
    }
}

/// The text parts of a message, one per line.
pub(crate) fn lines(message: &Message) -> String {
    let texts = message.content.iter().filter_map(|p| match p {
        veloce_proto::ContentPart::Text { text } => Some(text.clone()),
        veloce_proto::ContentPart::Image { name, .. } => Some(format!("[image: {name}]")),
        part => answer_of(part),
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// What the user wrote and attached, as `content` of the OpenAI APIs: a string,
/// or a list of parts if there is an image. `None` if there is nothing.
pub(crate) fn user_content(
    message: &Message,
    text: impl Fn(&str) -> serde_json::Value,
    image: impl Fn(String) -> serde_json::Value,
) -> Option<serde_json::Value> {
    use veloce_proto::ContentPart;
    let loaded = |p: &ContentPart| matches!(p, ContentPart::Image { data: Some(_), .. });
    if !message.content.iter().any(loaded) {
        let all = lines(message);
        return (!all.is_empty()).then_some(serde_json::Value::String(all));
    }
    let parts = message.content.iter().filter_map(|p| match p {
        ContentPart::Text { text: t } if !t.is_empty() => Some(text(t)),
        ContentPart::Image {
            media_type,
            data: Some(data),
            ..
        } => Some(image(format!("data:{media_type};base64,{data}"))),
        ContentPart::Image { name, .. } => Some(text(&format!("[image: {name}]"))),
        part => answer_of(part).map(|answer| text(&answer)),
    });
    Some(parts.collect())
}

/// Arguments of a tool call received in fragments. Invalid JSON is passed on
/// as a string: the tool will reject it and the model can correct it.
pub(crate) fn parse_arguments(raw: String) -> serde_json::Value {
    if raw.trim().is_empty() {
        return serde_json::json!({});
    }
    serde_json::from_str(&raw).unwrap_or(serde_json::Value::String(raw))
}

pub(crate) async fn check_status(
    response: reqwest::Response,
) -> Result<reqwest::Response, ProviderError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(ProviderError::Status {
        status: status.as_u16(),
        body: body.chars().take(500).collect(),
    })
}

#[cfg(test)]
mod replies_tests {
    use serde_json::json;
    use veloce_proto::{ContentPart, Message, Reply, Role};

    const TEXT: &str = "Answers to your questions:\n\n1. Format?\nCSV";

    fn human() -> Message {
        Message {
            role: Role::User,
            content: vec![ContentPart::Replies {
                call_id: "c1".into(),
                replies: vec![Reply::Skipped],
                text: TEXT.into(),
            }],
        }
    }

    /// What the human answered to `ask_user` is read as their own words,
    /// whatever the provider: no frame that says it is not from the user.
    #[test]
    fn replies_are_text_for_every_provider() {
        assert_eq!(super::answer_of(&human().content[0]).as_deref(), Some(TEXT));
        assert_eq!(super::lines(&human()), TEXT);
        let content = super::user_content(&human(), |t| json!({"text": t}), |u| json!(u));
        assert_eq!(content, Some(json!(TEXT)));
    }
}
