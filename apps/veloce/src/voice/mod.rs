//! The voice: what listens (`[voice.input]`) and what speaks
//! (`[voice.output]`) during a call, each chosen without the other.
//!
//! The local engines are programs that the human asks to install (`install`,
//! `catalog`), run only while a call needs them (`engine`). Of TinyASR, the
//! program is Veloce itself (`tinyasr`): only its models are downloaded. Another server, or the browser, may take their place; nothing
//! ever falls back from one to another: the voice of the human must not leave
//! for a third party without a word.

pub mod catalog;
pub mod cli;
pub mod engine;
#[cfg(test)]
pub mod fake;
pub mod files;
pub mod input;
pub mod install;
pub mod output;
pub mod settings;
pub mod tinyasr;
pub mod tongue;

/// A server that speaks the audio API of OpenAI: a local engine or another.
#[derive(Clone, PartialEq, Eq)]
pub struct Remote {
    /// `/v1` included, without a final `/`.
    pub url: String,
    pub key: Option<String>,
    pub model: Option<String>,
}

// The key never reaches a log.
impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("url", &self.url)
            .field("key", &self.key.as_ref().map(|_| "…"))
            .field("model", &self.model)
            .finish()
    }
}
