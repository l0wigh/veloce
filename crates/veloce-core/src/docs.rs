//! `~/.veloce/docs/` : documents que tous les bots peuvent lire, avec ou sans
//! dossier de travail. Ils ne peuvent pas y écrire.

use std::path::{Path, PathBuf};

use veloce_policy::{is_secret, resolve};

/// Référence de Veloce, récrite pour suivre la version du binaire.
const REFERENCE: &str = include_str!("../../../docs/LLM.md");
const REFERENCE_NAME: &str = "veloce.md";
const MAX_FILES: usize = 200;
const MAX_DEPTH: usize = 4;

fn folder(global: &Path) -> PathBuf {
    global.join("docs")
}

pub fn sync(global: &Path) -> std::io::Result<()> {
    let dir = folder(global);
    let file = dir.join(REFERENCE_NAME);
    if std::fs::read_to_string(&file).is_ok_and(|text| text == REFERENCE) {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::write(file, REFERENCE)
}

/// Le chemin réel de `name`, s'il reste dans le dossier des documents.
fn inside(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = resolve(root, name)?;
    // Un lien symbolique ne doit pas ouvrir le reste du disque.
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

/// Sans `name`, la liste des documents ; sinon ses lignes à partir d'`offset`.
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
        std::fs::write(root.join("docs/a.md"), "un\ndeux\ntrois\n").unwrap();
        std::fs::write(root.join("docs/.env"), "CLE=1").unwrap();
        std::os::unix::fs::symlink(root.join("config.toml"), root.join("docs/lien")).unwrap();

        assert_eq!(read(&root, None, 1, 9).unwrap(), "a.md\nveloce.md");
        assert_eq!(read(&root, Some("a.md"), 2, 1).unwrap(), "deux");
        let outside = root.join("config.toml");
        for name in ["../config.toml", "lien", ".env", outside.to_str().unwrap()] {
            assert!(read(&root, Some(name), 1, 9).is_err(), "{name}");
        }
    }
}
