//! OpenCode Zen: one base URL and one key, but the API format depends on the model.

use crate::{Anthropic, ChunkStream, OpenAiCompat, Provider, ProviderError, Request, Responses};

pub struct OpencodeZen {
    chat: OpenAiCompat,
    responses: Responses,
    messages: Anthropic,
}

impl OpencodeZen {
    pub fn new(base_url: &str, api_key: String) -> Result<Self, ProviderError> {
        Ok(Self {
            chat: OpenAiCompat::new(base_url, Some(api_key.clone()))?,
            responses: Responses::new(base_url, api_key.clone())?,
            messages: Anthropic::new(base_url, api_key)?.with_endpoint(base_url),
        })
    }

    /// Same header and identifier whatever the model.
    pub fn with_session_header(mut self, header: String) -> Self {
        self.chat = self.chat.with_session_header(header);
        self.responses.session = self.chat.session.clone();
        self.messages.session = self.chat.session.clone();
        self
    }

    /// The cap applies to each of the three endpoints separately.
    pub fn with_rate_limit(mut self, per_minute: Option<u32>) -> Self {
        self.chat = self.chat.with_rate_limit(per_minute);
        self.responses.per_minute = per_minute;
        self.messages = self.messages.with_rate_limit(per_minute);
        self
    }
}

impl Provider for OpencodeZen {
    fn stream(&self, request: Request) -> ChunkStream {
        if request.model.starts_with("claude-") {
            self.messages.stream(request)
        } else if request.model.starts_with("gpt-") {
            self.responses.stream(request)
        } else {
            self.chat.stream(request)
        }
    }
}
