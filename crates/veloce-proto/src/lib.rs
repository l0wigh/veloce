//! Protocole Veloce : le contrat partagé entre le cœur et toutes les interfaces.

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    ToolCall(ToolCall),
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

    /// Concaténation des parties textuelles.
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
    /// Nom d'un provider déclaré dans `config.toml`.
    pub provider: String,
    pub model: String,
    /// Nom d'un fichier de `personas/`, sans l'extension `.md`.
    #[serde(default)]
    pub persona: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

/// Tokens consommés. `input_tokens` inclut les tokens lus et écrits en cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

/// Interface → cœur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SendMessage {
        text: String,
    },
    /// Interrompt le tour en cours.
    Cancel,
}

/// Cœur → interface. Un tour se termine par `MessageEnd`, `Cancelled` ou `Error`.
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
    MessageEnd {
        id: u64,
        usage: Usage,
        stop_reason: Option<String>,
    },
    Cancelled {
        id: u64,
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
