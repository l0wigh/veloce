//! `~/.veloce/docs/`: documents that every bot can read, with or without a
//! working folder. They cannot write to it.

use std::path::{Path, PathBuf};

use veloce_policy::{is_secret, resolve};

/// Veloce reference (name, content), rewritten to follow the version of the binary.
pub const REFERENCE: &[(&str, &str)] = &[
    ("veloce.md", include_str!("../../../docs/llm/veloce.md")),
    (
        "veloce-config.md",
        include_str!("../../../docs/llm/veloce-config.md"),
    ),
    (
        "veloce-tools.md",
        include_str!("../../../docs/llm/veloce-tools.md"),
    ),
    (
        "veloce-mcp.md",
        include_str!("../../../docs/llm/veloce-mcp.md"),
    ),
    (
        "veloce-cli.md",
        include_str!("../../../docs/llm/veloce-cli.md"),
    ),
    (
        "veloce-web.md",
        include_str!("../../../docs/llm/veloce-web.md"),
    ),
    (
        "veloce-protocol.md",
        include_str!("../../../docs/PROTOCOL.md"),
    ),
];
const MAX_FILES: usize = 200;
const MAX_DEPTH: usize = 4;

fn folder(global: &Path) -> PathBuf {
    global.join("docs")
}

pub fn sync(global: &Path) -> std::io::Result<()> {
    let dir = folder(global);
    for (name, content) in REFERENCE {
        let file = dir.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|text| text == *content) {
            continue;
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::write(file, content)?;
    }
    Ok(())
}

/// All the documents, one after the other, each under a line with its name.
pub fn reference() -> String {
    REFERENCE
        .iter()
        .map(|(name, content)| format!("\n\n---\n<!-- {name} -->\n{content}"))
        .collect()
}

/// The real path of `name`, if it stays inside the documents folder.
fn inside(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = resolve(root, name)?;
    // A symbolic link must not open up the rest of the disk.
    if !path.starts_with(root) || is_secret(Path::new(name)) || is_secret(&path) {
        return Err(format!("{name}: not a readable document"));
    }
    Ok(path)
}

fn walk(root: &Path, dir: &Path, depth: usize, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(name) = path.strip_prefix(root) else {
            continue;
        };
        let name = name.to_string_lossy().into_owned();
        if found.len() >= MAX_FILES || inside(root, &name).is_err() {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < MAX_DEPTH {
                walk(root, &path, depth + 1, found);
            }
        } else if path.is_file() {
            found.push(name);
        }
    }
}

/// Documents of the human, without the reference that comes with the binary.
pub(crate) fn own(global: &Path) -> Vec<String> {
    let Ok(root) = folder(global).canonicalize() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    walk(&root, &root, 0, &mut found);
    found.retain(|name| is_own(&format!("docs/{name}")));
    found.sort();
    found
}

/// Whether `docs/<name>` may come from a backup: a plain relative path of the
/// documents folder, neither a secret nor the reference.
pub(crate) fn is_own(path: &str) -> bool {
    let Some(name) = path.strip_prefix("docs/") else {
        return false;
    };
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(|c: char| c == '\\' || c.is_control())
    };
    name.split('/').all(plain)
        && name.split('/').count() <= MAX_DEPTH + 1
        && !is_secret(Path::new(name))
        && !REFERENCE.iter().any(|(known, _)| *known == name)
}

/// Without `name`, the list of documents; otherwise its lines from `offset`.
pub fn read(
    global: &Path,
    name: Option<&str>,
    offset: usize,
    limit: usize,
) -> Result<String, String> {
    let root = folder(global)
        .canonicalize()
        .map_err(|_| "no documents".to_owned())?;
    let Some(name) = name else {
        let mut found = Vec::new();
        walk(&root, &root, 0, &mut found);
        found.sort();
        return Ok(found.join("\n"));
    };
    let text = std::fs::read_to_string(inside(&root, name)?).map_err(|e| format!("{name}: {e}"))?;
    Ok(text
        .lines()
        .skip(offset.max(1) - 1)
        .take(limit)
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_documents_are_readable() {
        let root = std::env::temp_dir().join(format!("veloce-docs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        sync(&root).unwrap();
        std::fs::write(root.join("config.toml"), "secret").unwrap();
        std::fs::write(root.join("docs/a.md"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(root.join("docs/.env"), "KEY=1").unwrap();
        std::os::unix::fs::symlink(root.join("config.toml"), root.join("docs/link")).unwrap();

        assert_eq!(
            read(&root, None, 1, 9).unwrap(),
            "a.md\nveloce-cli.md\nveloce-config.md\nveloce-mcp.md\nveloce-protocol.md\nveloce-tools.md\nveloce-web.md\nveloce.md"
        );
        assert_eq!(read(&root, Some("a.md"), 2, 1).unwrap(), "two");
        let outside = root.join("config.toml");
        for name in ["../config.toml", "link", ".env", outside.to_str().unwrap()] {
            assert!(read(&root, Some(name), 1, 9).is_err(), "{name}");
        }
    }

    #[test]
    fn sync_rewrites_ours_and_leaves_the_human_files() {
        let root = std::env::temp_dir().join(format!("veloce-docs-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        sync(&root).unwrap();
        let config = root.join("docs/veloce-config.md");
        std::fs::write(&config, "edited by hand").unwrap();
        std::fs::write(root.join("docs/notes.md"), "mine").unwrap();
        sync(&root).unwrap();
        let expected = REFERENCE.iter().find(|(n, _)| *n == "veloce-config.md");
        assert_eq!(
            std::fs::read_to_string(&config).unwrap(),
            expected.unwrap().1
        );
        assert_eq!(
            std::fs::read_to_string(root.join("docs/notes.md")).unwrap(),
            "mine"
        );
        assert!(reference().contains("<!-- veloce-config.md -->"));
    }
}
