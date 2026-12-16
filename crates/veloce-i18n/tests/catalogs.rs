//! Consistency between the code and the translation files.

use std::collections::BTreeMap;
use std::path::Path;

use veloce_i18n::{DEFAULT_LANG, embedded, embedded_files, parse, placeholders};

/// Keys of the command help: their English text is in the code (clap).
const HELP_PREFIX: &str = "cli.";

#[test]
fn files_are_valid_and_keys_unique() {
    let mut seen = BTreeMap::new();
    for (lang, file, source) in embedded_files() {
        let texts = parse(source).unwrap_or_else(|e| panic!("{lang}/{file}: {e}"));
        for key in texts.into_keys() {
            if let Some(other) = seen.insert((*lang, key.clone()), *file) {
                panic!("{lang}: `{key}` is in both {other} and {file}");
            }
        }
    }
}

#[test]
fn translations_match_english() {
    let english = embedded(DEFAULT_LANG);
    let mut problems = Vec::new();
    let mut langs: Vec<&str> = embedded_files().iter().map(|(l, _, _)| *l).collect();
    langs.dedup();
    for lang in langs.into_iter().filter(|l| *l != DEFAULT_LANG) {
        let texts = embedded(lang);
        for (key, text) in &texts {
            match english.get(key) {
                Some(reference) if placeholders(reference) != placeholders(text) => {
                    problems.push(format!("{lang}: placeholders of `{key}` differ"));
                }
                None if !key.starts_with(HELP_PREFIX) => {
                    problems.push(format!("{lang}: unknown key `{key}`"));
                }
                _ => {}
            }
        }
        for key in english.keys().filter(|k| !texts.contains_key(*k)) {
            problems.push(format!("{lang}: missing `{key}`"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // This file quotes `t!(` itself.
            if entry.file_name() != "target" && !path.ends_with("veloce-i18n/tests") {
                sources(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_key_used_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&root.join("apps"), &mut files);
    sources(&root.join("crates"), &mut files);
    let english = embedded(DEFAULT_LANG);
    let mut missing = Vec::new();
    for file in files {
        let code = std::fs::read_to_string(&file).unwrap();
        for (at, _) in code.match_indices("t!(") {
            // Not `assert!(`, `format!(`, etc.
            let previous = code[..at].chars().next_back();
            if previous.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let Some(rest) = code[at + 3..].trim_start().strip_prefix('"') else {
                continue;
            };
            let Some((key, _)) = rest.split_once('"') else {
                continue;
            };
            if !english.contains_key(key) {
                missing.push(format!("{}: `{key}`", file.display()));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn works_in_thiserror() {
    #[derive(Debug, thiserror::Error)]
    enum Error {
        #[error("{}", veloce_i18n::t!("i18n.invalid_file", path = .0, error = .1))]
        File(String, u8),
    }
    let text = Error::File("a.toml".into(), 3).to_string();
    assert_eq!(text, "invalid translation file a.toml: 3");
}
