//! Minimal context: archive, pruning of old results and compaction.
//! Everything that leaves the window stays reachable through `recall`.

use std::sync::Arc;

use futures::StreamExt;
use serde_json::{Value, json};
use veloce_memory::{Lock, Store};
use veloce_proto::{ContentPart, Message, Role, ToolDef, Usage};
use veloce_providers::{Chunk, Provider, Request};

pub(crate) const RECALL: &str = "recall";
/// Window assumed when the bot does not set it, in tokens.
const DEFAULT_WINDOW: u64 = 64_000;
/// Turns kept verbatim after a compaction.
const KEEP_TURNS: usize = 4;
/// A longer tool result is pruned once old.
const BIG_RESULT: usize = 2_000;

const SUMMARY_PROMPT: &str = "You compact a conversation so that it can continue without it. \
Reply with the new summary only, merging the previous one. Sections: facts, decisions, open \
tasks, files touched. Cite source message ids as #12. Keep exact names, numbers and paths.";

/// Durable part of a conversation.
pub(crate) struct Archive {
    pub store: Arc<Store>,
    conv: String,
    _lock: Lock,
    /// Id of each message of the history, in the same order.
    ids: Vec<i64>,
    pub summary: Option<String>,
}

/// Indices where turns start.
fn turn_starts(history: &[Message]) -> Vec<usize> {
    history
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == Role::User)
        .map(|(i, _)| i)
        .collect()
}

/// Rough estimate: four bytes per token.
fn tokens(messages: &[Message]) -> u64 {
    messages
        .iter()
        .flat_map(|m| &m.content)
        .filter(|p| !matches!(p, ContentPart::File(_)))
        .map(|p| serde_json::to_string(p).map_or(0, |s| s.len() as u64 / 4))
        .sum()
}

impl Archive {
    pub fn open(store: Arc<Store>, conv: String) -> Result<(Self, Vec<Message>), String> {
        let lock = store.claim(&conv)?;
        let (summary, saved) = store.load(&conv)?;
        let (ids, history) = saved.into_iter().unzip();
        let archive = Self {
            store,
            conv,
            _lock: lock,
            ids,
            summary,
        };
        Ok((archive, history))
    }

    /// Key of the conversation in the database.
    pub fn key(&self) -> &str {
        &self.conv
    }

    /// Id of the last message of the history that is stored, 0 without any.
    pub fn last_id(&self) -> i64 {
        self.ids.last().copied().unwrap_or(0)
    }

    pub fn user_turns(&self) -> Result<u64, String> {
        self.store.user_turns(&self.conv)
    }

    /// Archives the messages that appeared since the last call.
    pub fn save(&mut self, history: &[Message]) -> Result<(), String> {
        for message in &history[self.ids.len()..] {
            self.ids.push(self.store.append(&self.conv, message)?);
        }
        Ok(())
    }

    /// Replaces the big results of old turns with a reference to the archive.
    pub fn prune(&self, history: &mut [Message]) {
        let starts = turn_starts(history);
        let Some(&recent) = starts.iter().rev().nth(2) else {
            return;
        };
        for (message, id) in history[..recent].iter_mut().zip(&self.ids) {
            for part in &mut message.content {
                if let ContentPart::ToolResult { content, .. } | ContentPart::Answer { content, .. } =
                    part
                    && content.len() > BIG_RESULT
                {
                    *content = format!(
                        "[tool_result #{id}, ~{} tokens — recall(id={id})]",
                        content.len() / 4
                    );
                }
            }
        }
    }

    /// Summary placed at the head of the history.
    pub fn preamble(&self) -> Option<Message> {
        self.summary.as_ref().map(|summary| {
            Message::text(
                Role::User,
                format!("Summary of the earlier conversation (details: `recall`):\n{summary}"),
            )
        })
    }

    /// `recall` is only offered if there is something to retrieve.
    pub fn needs_recall(&self, history: &[Message]) -> bool {
        self.summary.is_some()
            || history.iter().flat_map(|m| &m.content).any(
                |p| matches!(p, ContentPart::ToolResult { content, .. } | ContentPart::Answer { content, .. }
                    if content.starts_with("[tool_result #")),
            )
    }

    pub fn recall(&self, args: &Value) -> Result<String, String> {
        if let Some(id) = args["id"].as_i64() {
            return self
                .store
                .recall(&self.conv, id)?
                .ok_or_else(|| format!("no message #{id}"));
        }
        let query = args["query"].as_str().ok_or("give `id` or `query`")?;
        let found = self.store.search_archive(&self.conv, query, 5)?;
        Ok(if found.is_empty() {
            "no match".into()
        } else {
            found
                .iter()
                .map(|(id, role, excerpt)| format!("#{id} {role}: {excerpt}"))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Beyond 70% of the window, summarises the old turns by merging them
    /// into the existing summary. Returns the number of messages that left the window.
    /// If interrupted midway, the history stays intact.
    pub async fn compact(
        &mut self,
        history: &mut Vec<Message>,
        provider: &dyn Provider,
        model: String,
        window: Option<u64>,
        overhead: u64,
    ) -> Result<Option<(usize, Usage)>, String> {
        let limit = window.unwrap_or(DEFAULT_WINDOW) * 7 / 10;
        let summary = self.summary.as_ref().map_or(0, |s| s.len() as u64 / 4);
        if overhead + summary + tokens(history) <= limit {
            return Ok(None);
        }
        let starts = turn_starts(history);
        // Fewer turns are kept if the latest ones are enough to fill the window.
        let cut = (1..=KEEP_TURNS.min(starts.len()))
            .rev()
            .map(|keep| starts[starts.len() - keep])
            .find(|&cut| tokens(&history[cut..]) <= limit / 2)
            .or(starts.last().copied())
            .unwrap_or(0);
        // Only already archived messages can leave the window.
        let cut = cut.min(self.ids.len());
        if cut == 0 {
            return Ok(None);
        }

        let mut text = format!(
            "Previous summary:\n{}\n\nMessages:\n",
            self.summary.as_deref().unwrap_or("(none)")
        );
        for (message, id) in history[..cut].iter().zip(&self.ids) {
            for part in &message.content {
                let line = match part {
                    ContentPart::Text { text } => text.clone(),
                    ContentPart::Image { name, .. } => format!("[image: {name}]"),
                    ContentPart::ToolCall(c) => {
                        format!("call {} {}", c.name, clip(&c.arguments.to_string()))
                    }
                    ContentPart::ToolResult { content, .. } => format!("result {}", clip(content)),
                    ContentPart::Answer {
                        command: Some(command),
                        content,
                        ..
                    } => format!(
                        "result of background command {}: {}",
                        clip(command),
                        clip(content)
                    ),
                    ContentPart::Answer { bot, content, .. } => {
                        format!("answer of bot {bot}: {}", clip(content))
                    }
                    ContentPart::Reasoning(_) | ContentPart::File(_) => continue,
                };
                let role = match message.role {
                    Role::User => "user",
                    Role::Assistant => "you",
                    // Text beside tool results was written by the user.
                    Role::Tool
                        if !matches!(
                            part,
                            ContentPart::ToolResult { .. } | ContentPart::Answer { .. }
                        ) =>
                    {
                        "user"
                    }
                    Role::Tool => "tool",
                };
                text.push_str(&format!("#{id} {role}: {line}\n"));
            }
        }
        let mut stream = provider.stream(Request {
            model,
            system: SUMMARY_PROMPT.into(),
            messages: vec![Message::text(Role::User, text)],
            max_tokens: None,
            tools: Vec::new(),
            session: Some(session_of(&self.conv)),
            reasoning: None,
        });
        let (mut summary, mut usage) = (String::new(), Usage::default());
        while let Some(chunk) = stream.next().await {
            match chunk.map_err(|e| e.to_string())? {
                Chunk::Text(part) => summary.push_str(&part),
                Chunk::Done { usage: spent, .. } => usage = spent,
                _ => {}
            }
        }
        if summary.trim().is_empty() {
            return Err(veloce_i18n::t!("core.context.empty_summary"));
        }
        self.store
            .summarize(&self.conv, &summary, self.ids[cut - 1])?;
        self.summary = Some(summary);
        self.ids.drain(..cut);
        history.drain(..cut);
        Ok(Some((cut, usage)))
    }
}

fn clip(text: &str) -> String {
    text.chars().take(500).collect()
}

pub(crate) fn recall_def() -> ToolDef {
    ToolDef {
        name: RECALL.into(),
        description: "Read an archived message of this conversation by id, or search them.".into(),
        schema: json!({"type": "object", "properties": {
            "id": {"type": "integer"}, "query": {"type": "string"}}}),
    }
}

/// Session identifier sent to the provider for a conversation key. Stable from
/// one run to the next (FNV-1a), distinct between conversations, and it does not
/// show the key itself.
pub(crate) fn session_of(conv: &str) -> String {
    let hash = conv.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("veloce-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::session_of;

    #[test]
    fn session_is_stable_and_distinct_per_conversation() {
        assert_eq!(session_of("chat#1"), session_of("chat#1"));
        assert_ne!(session_of("chat#1"), session_of("chat#2"));
        assert_ne!(session_of("chat#1"), session_of("chat#1/lead"));
        assert!(session_of("chat#1").starts_with("veloce-"));
        assert!(!session_of("chat#1").contains("chat"));
    }
}
