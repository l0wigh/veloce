//! Outils intégrés. Chaque outil déclare ce qu'il veut faire (`access`) avant
//! d'agir (`run`), pour que la policy décide entre les deux.

mod files;
mod shell;
mod web;

use std::path::PathBuf;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde_json::{Value, json};
use veloce_policy::{Access, Checkpoints, Mode};
use veloce_proto::ToolDef;

/// Taille maximale d'un résultat renvoyé au modèle.
const MAX_OUTPUT: usize = 16_000;

#[derive(Debug, Clone)]
pub struct Context {
    /// Chemin canonique.
    pub workspace: PathBuf,
    /// Dossier de Veloce, caché aux commandes.
    pub private: PathBuf,
    pub checkpoints: Checkpoints,
}

/// Contexte d'un appel autorisé.
#[derive(Debug, Clone)]
pub struct Call {
    pub args: Value,
    pub mode: Mode,
    /// Regroupe les écritures d'un même tour.
    pub turn: String,
}

pub trait Tool: Send + Sync {
    fn def(&self) -> ToolDef;
    fn access(&self, args: &Value, context: &Context) -> Result<Access, String>;
    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>>;
}

/// Outils intégrés correspondant aux noms demandés.
pub fn builtins(names: &[String]) -> Result<Vec<Arc<dyn Tool>>, String> {
    names
        .iter()
        .map(|name| -> Result<Arc<dyn Tool>, String> {
            Ok(match name.as_str() {
                "read" => Arc::new(files::Read),
                "write" => Arc::new(files::Write),
                "edit" => Arc::new(files::Edit),
                "glob" => Arc::new(files::Glob),
                "grep" => Arc::new(files::Grep),
                "shell" => Arc::new(shell::Shell),
                "http_fetch" => Arc::new(web::HttpFetch),
                other => return Err(format!("outil inconnu : {other}")),
            })
        })
        .collect()
}

fn def(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        schema: json!({"type": "object", "properties": properties, "required": required}),
    }
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("argument `{name}` (texte) requis"))
}

/// Garde le début et la fin : les erreurs sont souvent en dernier.
pub fn truncate(text: String) -> String {
    if text.len() <= MAX_OUTPUT {
        return text;
    }
    let start = text.floor_char_boundary(MAX_OUTPUT / 2);
    let end = text.ceil_char_boundary(text.len() - MAX_OUTPUT / 2);
    format!(
        "{}\n[… {} octets coupés …]\n{}",
        &text[..start],
        end - start,
        &text[end..]
    )
}
