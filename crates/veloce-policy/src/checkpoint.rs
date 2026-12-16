//! Copie des fichiers avant écriture, pour `veloce undo`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    existed: bool,
}

/// Points de reprise d'un workspace, groupés par tour.
#[derive(Debug, Clone)]
pub struct Checkpoints {
    dir: PathBuf,
}

#[derive(Debug, Default, PartialEq)]
pub struct Undone {
    pub restored: Vec<PathBuf>,
    /// Modifiés depuis par quelqu'un d'autre : laissés tels quels.
    pub skipped: Vec<PathBuf>,
}

/// FNV-1a : stable d'une version à l'autre.
fn hash(path: &Path) -> u64 {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        })
}

/// Identifiant de tour, croissant dans le temps.
pub fn turn_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:024}")
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

impl Checkpoints {
    pub fn new(global: &Path, workspace: &Path) -> Self {
        Self {
            dir: global
                .join("checkpoints")
                .join(format!("{:016x}", hash(workspace))),
        }
    }

    /// Écrit `content` après avoir conservé l'état précédent.
    pub fn write(&self, turn: &str, path: &Path, content: &[u8]) -> io::Result<()> {
        let dir = self.dir.join(turn);
        private_dir(&dir)?;
        let n = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .count();
        let name = format!("{n:05}");
        let existed = path.exists();
        if existed {
            fs::copy(path, dir.join(format!("{name}.old")))?;
        }
        fs::write(dir.join(format!("{name}.new")), content)?;
        let entry = Entry {
            path: path.to_owned(),
            existed,
        };
        let json = serde_json::to_vec(&entry)?;
        fs::write(dir.join(format!("{name}.json")), json)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, content)
    }

    /// Annule les écritures du dernier tour. `None` s'il n'y a rien à annuler.
    pub fn undo(&self) -> io::Result<Option<Undone>> {
        let turns = match fs::read_dir(&self.dir) {
            Ok(turns) => turns,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let Some(last) = turns.filter_map(Result::ok).map(|e| e.path()).max() else {
            return Ok(None);
        };
        let mut entries: Vec<PathBuf> = fs::read_dir(&last)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        entries.sort();

        let mut undone = Undone::default();
        for file in entries.iter().rev() {
            let entry: Entry = serde_json::from_slice(&fs::read(file)?)?;
            let written = fs::read(file.with_extension("new"))?;
            if fs::read(&entry.path).ok() != Some(written) {
                undone.skipped.push(entry.path);
                continue;
            }
            if entry.existed {
                fs::copy(file.with_extension("old"), &entry.path)?;
            } else {
                fs::remove_file(&entry.path)?;
            }
            undone.restored.push(entry.path);
        }
        fs::remove_dir_all(&last)?;
        Ok(Some(undone))
    }
}
