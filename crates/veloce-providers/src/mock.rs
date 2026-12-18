//! Provider without network, for the tests and to try Veloce without a key.
//!
//! It repeats the message, except for these prefixes, meant for testing an
//! interface: `!call <tool> <json arguments>` asks for that tool,
//! `!think <text>` reasons before answering, `!fail <text>` breaks the answer.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::stream;
use veloce_proto::{ContentPart, Reasoning, Role, ToolCall, Usage};

use crate::{Chunk, ChunkStream, Provider, ProviderError, Request};

#[derive(Default, Clone)]
pub struct MockProvider {
    replies: Arc<Mutex<VecDeque<Result<String, String>>>>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl MockProvider {
    /// Replies played in order; once exhausted, the mock repeats the last message.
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

fn done() -> Result<Chunk, ProviderError> {
    Ok(Chunk::Done {
        usage: Usage::default(),
        stop_reason: None,
    })
}

fn words(text: &str) -> impl Iterator<Item = Result<Chunk, ProviderError>> {
    text.split_inclusive(' ')
        .map(|word| Ok(Chunk::Text(word.to_owned())))
}

/// The chunks of a message starting with `!`; `number` makes call ids unique.
fn directive(text: &str, number: usize) -> Option<Vec<Result<Chunk, ProviderError>>> {
    let (verb, rest) = text.split_once(' ')?;
    Some(match verb {
        "!call" => {
            let (name, arguments) = rest.split_once(' ').unwrap_or((rest, "{}"));
            let call = ToolCall {
                id: format!("mock-{number}"),
                name: name.to_owned(),
                arguments: crate::parse_arguments(arguments.to_owned()),
            };
            vec![Ok(Chunk::ToolCall(call)), done()]
        }
        "!think" => {
            let reasoning = Reasoning {
                text: rest.to_owned(),
                ..Reasoning::default()
            };
            let mut chunks = vec![
                Ok(Chunk::ReasoningDelta(rest.to_owned())),
                Ok(Chunk::Reasoning(reasoning)),
            ];
            chunks.extend(words("(mock) done"));
            chunks.push(done());
            chunks
        }
        "!fail" => vec![Err(ProviderError::Stream(rest.to_owned()))],
        _ => return None,
    })
}

impl Provider for MockProvider {
    fn stream(&self, request: Request) -> ChunkStream {
        let scripted = self.replies.lock().unwrap().pop_front();
        let number = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request.clone());
            requests.len()
        };
        let last = request.messages.last();
        let text = last.map(|m| m.plain_text()).unwrap_or_default();
        // Only what the user wrote: never a tool result or a scripted test.
        // The first part of the message: the server may add lines of its own
        // after it (plan mode, a skill invoked), which are not the directive's.
        let directed = scripted
            .is_none()
            .then(|| last.filter(|m| m.role == Role::User))
            .flatten()
            .and_then(|m| match m.content.first() {
                Some(ContentPart::Text { text }) => directive(text, number),
                _ => None,
            });

        let chunks = directed.unwrap_or_else(|| {
            match scripted.unwrap_or_else(|| Ok(format!("(mock) {text}"))) {
                Ok(text) => words(&text).chain([done()]).collect(),
                Err(message) => vec![Err(ProviderError::Stream(message))],
            }
        });
        Box::pin(stream::iter(chunks))
    }
}
