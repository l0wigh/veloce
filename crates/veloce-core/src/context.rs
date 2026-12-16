//! Contexte minimal : archive, élagage des vieux résultats et compaction.
//! Tout ce qui sort de la fenêtre reste accessible par `recall`.

use std::sync::Arc;

use futures::StreamExt;
use serde_json::{Value, json};
use veloce_memory::{Lock, Store};
use veloce_proto::{ContentPart, Message, Role, ToolDef, Usage};
use veloce_providers::{Chunk, Provider, Request};

pub(crate) const RECALL: &str = "recall";
/// Fenêtre supposée quand le bot ne la précise pas, en tokens.
const DEFAULT_WINDOW: u64 = 64_000;
/// Tours gardés en clair après une compaction.
const KEEP_TURNS: usize = 4;
/// Un résultat d'outil plus long est élagué une fois ancien.
const BIG_RESULT: usize = 2_000;

const SUMMARY_PROMPT: &str = "You compact a conversation so that it can continue without it. \
Reply with the new summary only, merging the previous one. Sections: facts, decisions, open \
tasks, files touched. Cite source message ids as #12. Keep exact names, numbers and paths.";

/// Partie durable d'une conversation.
pub(crate) struct Archive {
    pub store: Arc<Store>,
    conv: String,
    _lock: Lock,
    /// Id de chaque message de l'historique, dans le même ordre.
    ids: Vec<i64>,
    pub summary: Option<String>,
}

/// Indices où commencent les tours.
fn turn_starts(history: &[Message]) -> Vec<usize> {
    history
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == Role::User)
        .map(|(i, _)| i)
        .collect()
}

/// Estimation grossière : quatre octets par token.
fn tokens(messages: &[Message]) -> u64 {
    messages
        .iter()
        .map(|m| serde_json::to_string(&m.content).map_or(0, |s| s.len() as u64 / 4))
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

    /// Clé de la conversation dans la base.
    pub fn key(&self) -> &str {
        &self.conv
    }

    pub fn user_turns(&self) -> Result<u64, String> {
        self.store.user_turns(&self.conv)
    }

    /// Archive les messages apparus depuis le dernier appel.
    pub fn save(&mut self, history: &[Message]) -> Result<(), String> {
        for message in &history[self.ids.len()..] {
            self.ids.push(self.store.append(&self.conv, message)?);
        }
        Ok(())
    }

    /// Remplace les gros résultats des anciens tours par un renvoi à l'archive.
    pub fn prune(&self, history: &mut [Message]) {
        let starts = turn_starts(history);
        let Some(&recent) = starts.iter().rev().nth(2) else {
            return;
        };
        for (message, id) in history[..recent].iter_mut().zip(&self.ids) {
            for part in &mut message.content {
                if let ContentPart::ToolResult { content, .. } = part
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

    /// Résumé placé en tête de l'historique.
    pub fn preamble(&self) -> Option<Message> {
        self.summary.as_ref().map(|summary| {
            Message::text(
                Role::User,
                format!("Summary of the earlier conversation (details: `recall`):\n{summary}"),
            )
        })
    }

    /// `recall` n'est proposé que s'il y a quelque chose à retrouver.
    pub fn needs_recall(&self, history: &[Message]) -> bool {
        self.summary.is_some()
            || history.iter().flat_map(|m| &m.content).any(
                |p| matches!(p, ContentPart::ToolResult { content, .. } if content.starts_with("[tool_result #")),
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

    /// Au-delà de 70 % de la fenêtre, résume les anciens tours en les fusionnant
    /// au résumé existant. Renvoie le nombre de messages sortis de la fenêtre.
    /// Interrompu en cours de route, l'historique reste intact.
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
        // On garde moins de tours si les derniers suffisent à remplir la fenêtre.
        let cut = (1..=KEEP_TURNS.min(starts.len()))
            .rev()
            .map(|keep| starts[starts.len() - keep])
            .find(|&cut| tokens(&history[cut..]) <= limit / 2)
            .or(starts.last().copied())
            .unwrap_or(0);
        // Seuls les messages déjà archivés peuvent sortir de la fenêtre.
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
                    ContentPart::ToolCall(c) => {
                        format!("call {} {}", c.name, clip(&c.arguments.to_string()))
                    }
                    ContentPart::ToolResult { content, .. } => format!("result {}", clip(content)),
                    ContentPart::Reasoning(_) => continue,
                };
                let role = match message.role {
                    Role::User => "user",
                    Role::Assistant => "you",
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
            return Err("résumé vide".into());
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
