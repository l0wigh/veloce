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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reasoning {
    pub text: String,
    /// Signature Anthropic du bloc.
    pub signature: Option<String>,
    /// Bloc chiffré (`redacted_thinking`).
    pub redacted: Option<String>,
}

/// Description d'un outil proposée au modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// Schéma JSON des arguments.
    pub schema: serde_json::Value,
}

/// Niveau d'autonomie du mode auto, du plus restreint au plus libre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Strict,
    Auto,
    /// Comme `Auto`, mais un modèle juge les demandes avant l'humain.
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
    /// Raisonnement du modèle, à renvoyer tel quel au provider pendant un tour avec outils.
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
    /// Outils autorisés. Aucun par défaut.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub policy: Profile,
    #[serde(default)]
    pub can_create_bots: bool,
    /// Bot créateur, seul autorisé à modifier ou retirer celui-ci.
    #[serde(default)]
    pub parent: Option<String>,
    /// Fenêtre du modèle en tokens ; la compaction démarre à 70 %.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Modèle du même provider, moins cher, pour les résumés.
    #[serde(default)]
    pub light_model: Option<String>,
    /// Réflexion tous les N messages (10 par défaut, 0 pour aucune). Sans effet
    /// sans l'outil `skills` ou `memory`.
    #[serde(default)]
    pub reflect_every: Option<u32>,
    /// Modèle du même provider qui juge les appels en profil `smart` ; à défaut
    /// `light_model`, puis `model`.
    #[serde(default)]
    pub judge_model: Option<String>,
}

/// Tokens consommés. `input_tokens` inclut les tokens lus et écrits en cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

/// Fil de discussion avec un bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: i64,
    pub bot: String,
    /// Dossier de travail ; sans lui, le bot n'accède à aucun fichier.
    pub folder: Option<String>,
    /// Début du premier message.
    pub title: String,
}

/// Commande ou événement rattaché à sa conversation : c'est ce qui circule
/// quand un même transport en porte plusieurs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub conversation: i64,
    #[serde(flatten)]
    pub payload: T,
}

/// Interface → cœur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SendMessage {
        text: String,
    },
    /// Réponse à `PermissionAsked`.
    Permission {
        call_id: String,
        allow: bool,
    },
    /// Interrompt le tour en cours ; met un salon en pause.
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
    /// Avis du juge (profil `smart`). Sans autorisation, `PermissionAsked` suit.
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
    },
    Cancelled {
        id: u64,
    },
    /// Le bot n'avait rien à ajouter.
    Passed {
        id: u64,
    },
    /// Le salon attend un nouveau message.
    Idle,
    /// Des messages anciens ont été résumés.
    Compacted {
        id: u64,
        messages: usize,
    },
    /// Ce que fait un bot sollicité pendant le tour `id`.
    Delegated {
        id: u64,
        bot: String,
        event: Box<Event>,
    },
    /// Message envoyé par une autre fenêtre de la même conversation.
    UserMessage {
        text: String,
    },
    /// La réflexion a retenu quelque chose.
    Learned {
        id: u64,
        summary: String,
    },
    /// Problème qui n'interrompt pas le tour.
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
