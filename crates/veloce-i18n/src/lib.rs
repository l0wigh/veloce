//! Translations of the text veloce shows to people.
//!
//! English (`locales/en/*.toml`) is the reference. A key missing from another
//! language falls back to English. Text read by models (prompts, built-in
//! skills, tool descriptions and tool results) is never translated: write it as
//! a plain English literal, not with [`t!`].

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::path::Path;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

pub const DEFAULT_LANG: &str = "en";

/// Flat `key -> text` table.
pub type Catalog = BTreeMap<String, String>;

struct Active {
    lang: String,
    texts: Catalog,
}

static ACTIVE: OnceLock<Active> = OnceLock::new();

thread_local! {
    static FORCE_ENGLISH: Cell<bool> = const { Cell::new(false) };
}

/// Translated text for a key, with `{name}` placeholders replaced.
///
/// ```
/// use veloce_i18n::t;
/// let text = t!("i18n.invalid_file", path = "de.toml", error = "oops");
/// assert_eq!(text, "invalid translation file de.toml: oops");
/// ```
#[macro_export]
macro_rules! t {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::format($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    };
}

fn flatten(prefix: &str, table: toml::Table, out: &mut Catalog) -> Result<(), String> {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            toml::Value::String(text) => {
                out.insert(key, text);
            }
            toml::Value::Table(inner) => flatten(&key, inner, out)?,
            _ => return Err(format!("`{key}` is not a string")),
        }
    }
    Ok(())
}

/// Reads a translation file into a flat catalog.
pub fn parse(source: &str) -> Result<Catalog, String> {
    let table = source.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let mut out = Catalog::new();
    flatten("", table, &mut out)?;
    Ok(out)
}

/// Embedded files as `(language, file name, content)`.
pub fn embedded_files() -> &'static [(&'static str, &'static str, &'static str)] {
    EMBEDDED
}

/// Embedded texts of a language. The files are checked by the tests.
pub fn embedded(lang: &str) -> Catalog {
    let mut out = Catalog::new();
    for (l, _, source) in EMBEDDED {
        if *l == lang {
            out.extend(parse(source).unwrap_or_default());
        }
    }
    out
}

fn english() -> &'static Catalog {
    static ENGLISH: OnceLock<Catalog> = OnceLock::new();
    ENGLISH.get_or_init(|| embedded(DEFAULT_LANG))
}

/// `fr_FR.UTF-8` -> `fr`. `C`, `POSIX` and malformed values give nothing.
fn normalize(value: &str) -> Option<String> {
    let lang = value
        .split(['_', '-', '.', '@'])
        .next()?
        .to_ascii_lowercase();
    ((2..=3).contains(&lang.len()) && lang.chars().all(|c| c.is_ascii_alphabetic())).then_some(lang)
}

/// `VELOCE_LANG`, then the config, then the system locale, else English.
pub fn detect(configured: Option<&str>, env: impl Fn(&str) -> Option<String>) -> String {
    let var = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(value) = var("VELOCE_LANG").or_else(|| configured.map(str::to_owned)) {
        return normalize(&value).unwrap_or_else(|| DEFAULT_LANG.into());
    }
    var("LC_ALL")
        .or_else(|| var("LC_MESSAGES"))
        .or_else(|| var("LANG"))
        .and_then(|v| normalize(&v))
        .unwrap_or_else(|| DEFAULT_LANG.into())
}

/// Embedded translation, overridden by `<dir>/<lang>.toml`.
fn load(lang: &str, dir: Option<&Path>) -> (Catalog, Option<String>) {
    let mut texts = embedded(lang);
    let Some(path) = dir.map(|d| d.join(format!("{lang}.toml"))) else {
        return (texts, None);
    };
    let warning = match std::fs::read_to_string(&path) {
        Ok(source) => match parse(&source) {
            Ok(user) => {
                texts.extend(user);
                None
            }
            Err(e) => Some(t!("i18n.invalid_file", path = path.display(), error = e)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(t!("i18n.invalid_file", path = path.display(), error = e)),
    };
    (texts, warning)
}

/// Sets the language once, at startup; without it everything is English.
/// `dir` holds the user's translations. Returns a warning to show if a user
/// file could not be read.
pub fn init(configured: Option<&str>, dir: Option<&Path>) -> Option<String> {
    let lang = detect(configured, |name| std::env::var(name).ok());
    let (texts, warning) = if lang == DEFAULT_LANG {
        // An `en.toml` of the user may still reword English texts.
        load(DEFAULT_LANG, dir)
    } else {
        load(&lang, dir)
    };
    let _ = ACTIVE.set(Active { lang, texts });
    warning
}

/// Active language code.
pub fn language() -> &'static str {
    ACTIVE.get().map_or(DEFAULT_LANG, |a| a.lang.as_str())
}

/// Runs a synchronous closure with English texts, for messages sent to a model
/// or a protocol client.
pub fn in_english<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            FORCE_ENGLISH.set(self.0);
        }
    }
    let _restore = Restore(FORCE_ENGLISH.replace(true));
    f()
}

/// Text of the active translation only, without the English fallback. Used for
/// texts whose English version lives in the code, such as the command help.
pub fn translation(key: &str) -> Option<&'static str> {
    if FORCE_ENGLISH.get() {
        return None;
    }
    ACTIVE.get()?.texts.get(key).map(String::as_str)
}

/// Replaces `{name}` placeholders in one pass: values are never expanded.
fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let found = rest.find('}').and_then(|end| {
            let name = &rest[1..end];
            let value = args.iter().find(|(n, _)| *n == name)?.1;
            Some((value, end))
        });
        match found {
            Some((value, end)) => {
                out.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Implementation of [`t!`].
pub fn format(key: &str, args: &[(&str, &dyn Display)]) -> String {
    let template = translation(key)
        .or_else(|| english().get(key).map(String::as_str))
        .unwrap_or(key);
    fill(template, args)
}

/// Names of the `{placeholders}` of a text.
pub fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    /// Translated keys among the English ones.
    pub translated: usize,
    pub total: usize,
}

/// English, the embedded translations and the user's files.
pub fn languages(dir: Option<&Path>) -> Vec<Language> {
    let mut codes: BTreeSet<String> = EMBEDDED.iter().map(|(l, _, _)| (*l).to_owned()).collect();
    if let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "toml")
                && let Some(code) = path.file_stem().and_then(|s| s.to_str())
                && normalize(code).as_deref() == Some(code)
            {
                codes.insert(code.to_owned());
            }
        }
    }
    let total = english().len();
    codes
        .into_iter()
        .map(|code| {
            let translated = if code == DEFAULT_LANG {
                total
            } else {
                let texts = load(&code, dir).0;
                english().keys().filter(|k| texts.contains_key(*k)).count()
            };
            Language {
                code,
                translated,
                total,
            }
        })
        .collect()
}

/// A translation file holding every English text, ready to be translated.
pub fn template() -> String {
    let mut out = String::from(
        "# Translate the values, keep the keys and the {placeholders}.\n\
         # Save as locales/<lang>.toml in the veloce directory.\n\n",
    );
    for (key, text) in english() {
        let key = toml::Value::String(key.clone());
        let text = toml::Value::String(text.clone());
        out.push_str(&format!("{key} = {text}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_detection() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert_eq!(detect(None, env(&[])), "en");
        assert_eq!(detect(None, env(&[("LANG", "fr_FR.UTF-8")])), "fr");
        assert_eq!(detect(None, env(&[("LANG", "C.UTF-8")])), "en");
        assert_eq!(detect(Some("de"), env(&[("LANG", "fr_FR.UTF-8")])), "de");
        assert_eq!(
            detect(Some("de"), env(&[("VELOCE_LANG", "fr"), ("LANG", "it_IT")])),
            "fr"
        );
        assert_eq!(detect(Some("../x"), env(&[])), "en");
    }

    #[test]
    fn placeholders_are_filled_once() {
        let text = fill("{a} {b} {missing} {", &[("a", &"{b}"), ("b", &2)]);
        assert_eq!(text, "{b} 2 {missing} {");
    }

    #[test]
    fn user_file_overrides_embedded() {
        let dir = std::env::temp_dir().join(format!("veloce-i18n-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("de.toml"),
            "[i18n]\ninvalid_file = \"Datei {path}: {error}\"\n",
        )
        .unwrap();
        let (texts, warning) = load("de", Some(&dir));
        assert_eq!(texts["i18n.invalid_file"], "Datei {path}: {error}");
        assert_eq!(warning, None);
        let listed = languages(Some(&dir));
        assert!(listed.iter().any(|l| l.code == "de" && l.translated == 1));

        std::fs::write(dir.join("de.toml"), "not toml =").unwrap();
        assert!(load("de", Some(&dir)).1.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn template_can_be_read_back() {
        assert_eq!(&parse(&template()).unwrap(), english());
    }
}
