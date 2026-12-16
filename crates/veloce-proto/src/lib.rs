//! Veloce protocol: the contract shared by the core and all interfaces.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reasoning {
    pub text: String,
    /// Anthropic signature of the block.
    pub signature: Option<String>,
    /// Encrypted block (`redacted_thinking`).
    pub redacted: Option<String>,
}

/// Description of a tool offered to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// JSON schema of the arguments.
    pub schema: serde_json::Value,
}

/// Autonomy level of auto mode, from the most restricted to the freest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Strict,
    Auto,
    /// Like `Auto`, but a model judges the requests before the human.
    #[default]
    Smart,
    Yolo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    ToolCall(ToolCall),
    /// Model reasoning, to send back as is to the provider during a turn with tools.
    Reasoning(Reasoning),
    ToolResult {
        call_id: String,
        content: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentPart>,
}

impl Message {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            content: vec![ContentPart::Text { text: text.into() }],
        }
    }

    /// Concatenation of the text parts.
    pub fn plain_text(&self) -> String {
        self.content
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotSpec {
    pub name: String,
    /// Name of a provider declared in `config.toml`.
    pub provider: String,
    pub model: String,
    /// Name of a file in `personas/`, without the `.md` extension.
    #[serde(default)]
    pub persona: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Allowed tools. None by default.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub policy: Profile,
    #[serde(default)]
    pub can_create_bots: bool,
    /// Creator bot, the only one allowed to modify or remove this one.
    #[serde(default)]
    pub parent: Option<String>,
    /// Model window in tokens; compaction starts at 70%.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Cheaper model of the same provider, for summaries.
    #[serde(default)]
    pub light_model: Option<String>,
    /// Reflection every N messages (10 by default, 0 for none). No effect
    /// without the `skills` or `memory` tool.
    #[serde(default)]
    pub reflect_every: Option<u32>,
    /// Model of the same provider that judges calls in the `smart` profile;
    /// falls back to `light_model`, then `model`.
    #[serde(default)]
    pub judge_model: Option<String>,
}

/// Consumed tokens. `input_tokens` includes the tokens read from and written to cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

/// Conversation thread with a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: i64,
    pub bot: String,
    /// Working folder; without it, the bot has access to no file.
    pub folder: Option<String>,
    /// Beginning of the first message.
    pub title: String,
}

/// Command or event tied to its conversation: this is what travels
/// when a single transport carries several of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub conversation: i64,
    #[serde(flatten)]
    pub payload: T,
}

/// Interface → core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SendMessage {
        text: String,
    },
    /// Answer to `PermissionAsked`.
    Permission {
        call_id: String,
        allow: bool,
    },
    /// Interrupts the current turn; pauses a room.
    Cancel,
}

/// Core → interface. A turn ends with `MessageEnd`, `Cancelled` or `Error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    MessageStart {
        id: u64,
        bot: String,
    },
    Delta {
        id: u64,
        text: String,
    },
    ToolCallRequested {
        id: u64,
        call: ToolCall,
    },
    PermissionAsked {
        id: u64,
        call_id: String,
        summary: String,
        reason: String,
    },
    /// Verdict of the judge (`smart` profile). Without approval, `PermissionAsked` follows.
    Judged {
        id: u64,
        call_id: String,
        allowed: bool,
        reason: String,
    },
    ToolResult {
        id: u64,
        call_id: String,
        content: String,
        is_error: bool,
    },
    MessageEnd {
        id: u64,
        usage: Usage,
        stop_reason: Option<String>,
        /// Dollars spent by the turn, consulted bots included; absent if no
        /// call has a known price.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        /// Some calls have no known price and are left out of `cost_usd`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cost_partial: bool,
    },
    Cancelled {
        id: u64,
    },
    /// The bot had nothing to add.
    Passed {
        id: u64,
    },
    /// The room is waiting for a new message.
    Idle,
    /// Old messages have been summarized.
    Compacted {
        id: u64,
        messages: usize,
    },
    /// What a consulted bot does during turn `id`.
    Delegated {
        id: u64,
        bot: String,
        event: Box<Event>,
    },
    /// Message sent by another window of the same conversation.
    UserMessage {
        text: String,
    },
    /// Reflection has retained something.
    Learned {
        id: u64,
        summary: String,
    },
    /// Problem that does not interrupt the turn.
    Warning {
        message: String,
    },
    Error {
        message: String,
    },
}

impl Event {
    pub fn ends_turn(&self) -> bool {
        matches!(
            self,
            Self::MessageEnd { .. } | Self::Cancelled { .. } | Self::Error { .. }
        )
    }
}
