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
/// Window assumed during a turn when the bot does not set it, in tokens. Higher
/// than `DEFAULT_WINDOW`: lightening too early would make the bot read its
/// files again for nothing.
const TURN_WINDOW: u64 = 128_000;
/// A longer text is cut in the request for a summary, in characters.
const SUMMARY_TEXT: usize = 4_000;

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
pub(crate) fn tokens(messages: &[Message]) -> u64 {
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

    /// Ids of the stored messages, the first of the history.
    pub fn ids(&self) -> &[i64] {
        &self.ids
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
                    *content = reference(content, Some(*id));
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

    /// Whether `compact` would summarise something now.
    pub fn needs_compaction(
        &self,
        history: &[Message],
        window: Option<u64>,
        overhead: u64,
    ) -> bool {
        self.cut(history, window, overhead).is_some()
    }

    /// Where the history is cut: the messages before leave the window. None if
    /// the window is not full enough or nothing archived can leave.
    fn cut(&self, history: &[Message], window: Option<u64>, overhead: u64) -> Option<usize> {
        let limit = window.unwrap_or(DEFAULT_WINDOW) * 7 / 10;
        let summary = self.summary.as_ref().map_or(0, |s| s.len() as u64 / 4);
        if overhead + summary + tokens(history) <= limit {
            return None;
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
        (cut > 0).then_some(cut)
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
        let Some(cut) = self.cut(history, window, overhead) else {
            return Ok(None);
        };

        let mut text = format!(
            "Previous summary:\n{}\n\nMessages:\n",
            self.summary.as_deref().unwrap_or("(none)")
        );
        // The lines of each message, to leave out whole ones if need be.
        let mut blocks = Vec::with_capacity(cut);
        for (message, id) in history[..cut].iter().zip(&self.ids) {
            let mut block = String::new();
            for part in &message.content {
                let line = match part {
                    ContentPart::Text { text } => ends(text),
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
                    ContentPart::Replies { text, .. } => ends(text),
                    ContentPart::GoalNudge(nudge) => ends(&nudge.text),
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
                block.push_str(&format!("#{id} {role}: {line}\n"));
            }
            blocks.push((*id, block));
        }
        // Half of the window, at four bytes per token, previous summary included.
        let room = window.unwrap_or(DEFAULT_WINDOW).saturating_mul(2);
        let room = usize::try_from(room).unwrap_or(usize::MAX);
        text.push_str(&fit(&blocks, room.saturating_sub(text.len())));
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

/// Start and end of a long text.
fn ends(text: &str) -> String {
    let length = text.chars().count();
    if length <= SUMMARY_TEXT {
        return text.to_owned();
    }
    let start: String = text.chars().take(SUMMARY_TEXT / 2).collect();
    let end: String = text.chars().skip(length - SUMMARY_TEXT / 2).collect();
    let cut = length - SUMMARY_TEXT;
    format!("{start}\n[… {cut} characters omitted …]\n{end}")
}

/// The blocks, or if they exceed `room` bytes the first and the last ones, with
/// the ids of those missing between them.
fn fit(blocks: &[(i64, String)], room: usize) -> String {
    let join = |blocks: &[(i64, String)]| blocks.iter().map(|(_, b)| b.as_str()).collect();
    if blocks.iter().map(|(_, b)| b.len()).sum::<usize>() <= room {
        return join(blocks);
    }
    let (mut head, mut tail, mut used) = (0, blocks.len(), 0);
    while head < tail && used + blocks[head].1.len() <= room / 2 {
        used += blocks[head].1.len();
        head += 1;
    }
    while head < tail && used + blocks[tail - 1].1.len() <= room {
        used += blocks[tail - 1].1.len();
        tail -= 1;
    }
    let start: String = join(&blocks[..head]);
    let end: String = join(&blocks[tail..]);
    let (first, last) = (blocks[head].0, blocks[tail - 1].0);
    format!("{start}[messages #{first} to #{last} omitted — readable with `recall`]\n{end}")
}

/// What stands for a tool result left out: archived, it can be read again.
fn reference(content: &str, id: Option<i64>) -> String {
    let tokens = content.len() / 4;
    match id {
        Some(id) => format!("[tool_result #{id}, ~{tokens} tokens — recall(id={id})]"),
        None => format!(
            "[tool_result removed to save room, ~{tokens} tokens — call the tool again if you need it]"
        ),
    }
}

/// Replaces the big results of a message.
fn lighten(message: &mut Message, id: Option<i64>) -> bool {
    let mut replaced = false;
    for part in &mut message.content {
        if let ContentPart::ToolResult { content, .. } | ContentPart::Answer { content, .. } = part
            && content.len() > BIG_RESULT
        {
            *content = reference(content, id);
            replaced = true;
        }
    }
    replaced
}

/// What a running turn leaves out of what it sends. Only the copy sent is
/// changed, the same way from one step to the next, so that the prompt cache
/// holds until the window fills up again.
#[derive(Default)]
pub(crate) struct Lightening {
    /// The big results of the messages before this one are left out.
    upto: usize,
    /// Estimate of the last request.
    sent: u64,
    /// Tokens the provider counted for the last call, and our estimate of the
    /// same content.
    counted: Option<(u64, u64)>,
    /// A result is replaced by its archive id: `recall` must be offered.
    pub recall: bool,
}

impl Lightening {
    /// Prepares the messages to send, the preamble aside: its size is part of
    /// `overhead`, with the system prompt. `ids` are those of the first
    /// messages, the archived ones. With `grow`, beyond 70% of the window the
    /// oldest big results are left out until below 40%, those of the last two
    /// steps excepted.
    pub fn apply(
        &mut self,
        messages: &mut [Message],
        ids: &[i64],
        overhead: u64,
        window: Option<u64>,
        grow: bool,
    ) {
        for (i, message) in messages.iter_mut().enumerate().take(self.upto) {
            self.recall |= lighten(message, ids.get(i).copied()) && i < ids.len();
        }
        let local = overhead + tokens(messages);
        // The last measure, plus what came since, if more than our estimate.
        let mut size = self.counted.map_or(local, |(counted, then)| {
            local.max(counted + local.saturating_sub(then))
        });
        let window = window.unwrap_or(TURN_WINDOW);
        if grow && size > window.saturating_mul(7) / 10 {
            let steps = messages.iter().enumerate().rev();
            let kept = steps
                .filter(|(_, m)| m.role == Role::Assistant)
                .nth(1)
                .map_or(0, |(i, _)| i);
            while self.upto < kept && size > window.saturating_mul(4) / 10 {
                let message = &mut messages[self.upto..=self.upto];
                let before = tokens(message);
                let id = ids.get(self.upto).copied();
                self.recall |= lighten(&mut message[0], id) && id.is_some();
                size = size.saturating_sub(before.saturating_sub(tokens(message)));
                self.upto += 1;
            }
        }
        self.sent = overhead + tokens(messages);
    }

    /// Takes the usage of the call that answered with `reply`. `input_tokens`
    /// includes what was read from the cache.
    pub fn counted(&mut self, usage: Usage, reply: &[ContentPart]) {
        let reply = Message {
            role: Role::Assistant,
            content: reply.to_vec(),
        };
        // Some providers count nothing.
        self.counted = (usage.input_tokens > 0).then(|| {
            (
                usage.input_tokens + usage.output_tokens,
                self.sent + tokens(std::slice::from_ref(&reply)),
            )
        });
    }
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
