//! Adaptateurs d'inférence. Format interne unifié, streaming de bout en bout.

mod anthropic;
mod gemini;
mod mock;
mod openai;
mod retry;

pub use anthropic::Anthropic;
pub use gemini::Gemini;
pub use mock::MockProvider;
pub use openai::OpenAiCompat;

use futures::stream::BoxStream;
pub use veloce_proto::ToolDef;
use veloce_proto::{Message, Reasoning, ToolCall, Usage};

#[derive(Debug, Clone)]
pub struct Request {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
    pub tools: Vec<ToolDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Chunk {
    Text(String),
    Reasoning(Reasoning),
    ToolCall(ToolCall),
    /// Toujours le dernier élément d'un flux réussi.
    Done {
        usage: Usage,
        stop_reason: Option<String>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("requête HTTP : {0}")]
    Http(#[from] reqwest::Error),
    #[error("le provider a répondu {status} : {body}")]
    Status { status: u16, body: String },
    #[error("flux invalide : {0}")]
    Stream(String),
}

pub type ChunkStream = BoxStream<'static, Result<Chunk, ProviderError>>;

pub trait Provider: Send + Sync {
    fn stream(&self, request: Request) -> ChunkStream;
}

pub(crate) fn http_client() -> Result<reqwest::Client, ProviderError> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(300))
        .build()?)
}

/// Arguments d'un appel d'outil reçus en fragments. Un JSON invalide est
/// transmis comme chaîne : l'outil le refusera et le modèle pourra corriger.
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
