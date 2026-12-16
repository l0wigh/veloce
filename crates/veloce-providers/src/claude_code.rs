//! Claude through the installed `claude` program and its own sign-in.

use std::path::PathBuf;

use futures::StreamExt;

use crate::{ChunkStream, Provider, ProviderError, Request};

pub struct ClaudeCode {
    command: String,
    workdir: PathBuf,
}

impl ClaudeCode {
    /// `workdir` is a private empty directory, created on use.
    pub fn new(command: &str, workdir: PathBuf) -> Self {
        Self {
            command: command.to_owned(),
            workdir,
        }
    }
}

impl Provider for ClaudeCode {
    fn stream(&self, _request: Request) -> ChunkStream {
        let message = format!(
            "{} in {}: not implemented",
            self.command,
            self.workdir.display()
        );
        futures::stream::once(async move { Err(ProviderError::Stream(message)) }).boxed()
    }
}
