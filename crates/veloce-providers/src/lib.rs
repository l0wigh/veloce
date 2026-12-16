//! Adaptateurs d'inférence. Format interne unifié, streaming de bout en bout.

mod anthropic;
mod mock;
mod openai;

pub use anthropic::Anthropic;
pub use mock::MockProvider;
pub use openai::OpenAiCompat;

use futures::stream::BoxStream;
use veloce_proto::{Message, Usage};

#[derive(Debug, Clone)]
pub struct Request {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Chunk {
    Text(String),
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
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(300))
        .build()?)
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
