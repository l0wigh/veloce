//! `[voice]` of the global `config.toml`, read by `veloce-core`, written here.

use std::path::Path;

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item, Table, TableLike, value};
use veloce_core::config::VoiceConfig;
use veloce_proto::{VoiceEngine, VoiceSide};

/// Writes `[voice]` in a config file, keeping the rest of it, comments included.
pub fn save(path: &Path, voice: &VoiceConfig) -> Result<()> {
    // The providers and the MCP servers are written in the same file.
    let _lock = crate::setup::files();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let mut document: DocumentMut = text.parse().with_context(|| path.display().to_string())?;
    let table = child(document.as_table_mut(), "voice", true)?;
    write(child(table, "input", false)?, &voice.input);
    write(child(table, "output", false)?, &voice.output);
    let text = document.to_string();
    crate::setup::write_atomic(path, &text)
}

fn child<'a>(
    parent: &'a mut dyn TableLike,
    name: &str,
    implicit: bool,
) -> Result<&'a mut dyn TableLike> {
    let new = || {
        let mut table = Table::new();
        table.set_implicit(implicit);
        Item::Table(table)
    };
    parent
        .entry(name)
        .or_insert_with(new)
        .as_table_like_mut()
        .with_context(|| format!("`{name}` is not a table"))
}

fn write(table: &mut dyn TableLike, side: &VoiceSide) {
    let engine = match side.engine {
        VoiceEngine::Local => "local",
        VoiceEngine::Openai => "openai",
        VoiceEngine::Browser => "browser",
    };
    for (key, text) in [
        ("engine", Some(engine)),
        ("language", side.language.as_deref()),
        ("voice", side.voice.as_deref()),
        ("url", side.url.as_deref()),
        ("api_key_env", side.api_key_env.as_deref()),
        ("package", side.package.map(super::catalog::slug)),
        ("model", side.model.as_deref()),
    ] {
        match (text, table.get_mut(key)) {
            (None, _) => {
                table.remove(key);
            }
            // As it is, with its comment.
            (Some(text), Some(item)) if item.as_str() == Some(text) => {}
            (Some(text), Some(item)) => *item = value(text),
            (Some(text), None) => {
                table.insert(key, value(text));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rest_of_the_file_is_kept() {
        let path = std::env::temp_dir().join(format!("veloce-voice-set-{}", std::process::id()));
        let start = "# mine\nlanguage = \"fr\"\n\n[voice.input]\nengine = \"openai\" # Groq\nurl = \"https://a.example/v1\"\n\n[web]\npublic_url = \"https://x.example\" # here\n";
        std::fs::write(&path, start).unwrap();
        let mut voice = VoiceConfig {
            input: VoiceSide {
                engine: VoiceEngine::Openai,
                url: Some("https://b.example/v1".into()),
                api_key_env: Some("SOME_KEY".into()),
                ..VoiceSide::default()
            },
            output: VoiceSide {
                voice: Some("jean".into()),
                ..VoiceSide::default()
            },
        };
        save(&path, &voice).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# mine\nlanguage = \"fr\"\n"), "{text}");
        assert!(text.contains("engine = \"openai\" # Groq"), "{text}");
        assert!(text.contains("public_url = \"https://x.example\" # here"));
        assert!(!text.contains("[voice]"), "{text}");
        #[derive(serde::Deserialize)]
        struct File {
            voice: VoiceConfig,
        }
        let read = |text: &str| toml::from_str::<File>(text).unwrap().voice;
        assert_eq!(read(&text), voice);
        // What is no longer set goes away.
        voice.input = VoiceSide::default();
        save(&path, &voice).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(read(&text), voice);
        assert!(!text.contains("b.example") && !text.contains("SOME_KEY"));
        std::fs::remove_file(&path).unwrap();
        // Without a file, one is made.
        save(&path, &voice).unwrap();
        assert_eq!(read(&std::fs::read_to_string(&path).unwrap()), voice);
        // One that cannot be read is left alone.
        std::fs::write(&path, "voice = 3\n").unwrap();
        assert!(save(&path, &voice).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "voice = 3\n");
        std::fs::remove_file(&path).unwrap();
    }
}
