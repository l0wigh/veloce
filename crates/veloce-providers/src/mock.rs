//! Provider sans réseau pour les tests et pour essayer la CLI sans clé.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use veloce_proto::Usage;

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request};

#[derive(Default, Clone)]
pub struct MockProvider {
    replies: Arc<Mutex<VecDeque<Result<String, String>>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl MockProvider {
    /// Réponses jouées dans l'ordre ; une fois épuisées, le mock répète le dernier message.
    pub fn scripted<I: IntoIterator<Item = Result<String, String>>>(replies: I) -> Self {
        Self {
            replies: Arc::new(Mutex::new(replies.into_iter().collect())),
            ..Self::default()
        }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

impl Provider for MockProvider {
    fn stream(&self, request: Request) -> ChunkStream {
        let reply = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| {
            let last = request
                .messages
                .last()
                .map(|m| m.plain_text())
                .unwrap_or_default();
            Ok(format!("(mock) {last}"))
        });
        self.requests.lock().unwrap().push(request);

        let chunks: Vec<Result<Chunk, ProviderError>> = match reply {
            Ok(text) => text
                .split_inclusive(' ')
                .map(|word| Ok(Chunk::Text(word.to_owned())))
                .chain([Ok(Chunk::Done {
                    usage: Usage::default(),
                    stop_reason: None,
                })])
                .collect(),
            Err(message) => vec![Err(ProviderError::Stream(message))],
        };
        Box::pin(stream::iter(chunks))
    }
}
