//! Copy of files before writing, for `veloce undo`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    existed: bool,
}

/// Checkpoints of a workspace, grouped by turn.
#[derive(Debug, Clone)]
pub struct Checkpoints {
    dir: PathBuf,
}

/// Most recent turns kept per workspace; older ones are purged.
const MAX_TURNS: usize = 50;
/// Turns older than this are purged (30 days, in nanoseconds).
const MAX_AGE_NANOS: u128 = 30 * 24 * 3600 * 1_000_000_000;

#[derive(Debug, Default, PartialEq)]
pub struct Undone {
    pub restored: Vec<PathBuf>,
    /// Modified since by someone else: left as they are.
    pub skipped: Vec<PathBuf>,
}

/// FNV-1a: stable from one version to the next.
fn hash(path: &Path) -> u64 {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        })
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// Turn identifier, increasing over time.
pub fn turn_id() -> String {
    format!("{:024}", now_nanos())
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

    /// Removes the turns beyond `MAX_TURNS` and those older than `MAX_AGE_NANOS`.
    /// The newest turn is always kept, so that `undo` still has something to revert.
    fn purge(&self) -> io::Result<()> {
        let mut turns: Vec<(u128, PathBuf)> = fs::read_dir(&self.dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                let nanos = e.file_name().to_str()?.parse().ok()?;
                Some((nanos, e.path()))
            })
            .collect();
        turns.sort();
        let now = now_nanos();
        let len = turns.len();
        for (i, (nanos, path)) in turns.iter().enumerate() {
            if i + 1 == len {
                break;
            }
            let too_many = len - i > MAX_TURNS;
            let too_old = now.saturating_sub(*nanos) > MAX_AGE_NANOS;
            if too_many || too_old {
                fs::remove_dir_all(path)?;
            }
        }
        Ok(())
    }

    /// Writes `content` after keeping the previous state.
    pub fn write(&self, turn: &str, path: &Path, content: &[u8]) -> io::Result<()> {
        // The bots of a turn record under the same one: never two entries with
        // the same number.
        static RECORDING: Mutex<()> = Mutex::new(());
        let _recording = RECORDING.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = self.dir.join(turn);
        let new_turn = !dir.exists();
        private_dir(&dir)?;
        if new_turn {
            // Best effort: a failed purge must never fail the write.
            let _ = self.purge();
        }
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

    /// Undoes the writes of the last turn. `None` if there is nothing to undo.
    pub fn undo(&self) -> io::Result<Option<Undone>> {
        self.undo_where(|_| true)
    }

    /// The same for the last of the turns that `mine` accepts, by identifier.
    pub fn undo_where(&self, mine: impl Fn(&str) -> bool) -> io::Result<Option<Undone>> {
        let turns = match fs::read_dir(&self.dir) {
            Ok(turns) => turns,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mine = |e: &fs::DirEntry| e.file_name().to_str().is_some_and(&mine);
        let turns = turns.filter_map(Result::ok).filter(mine);
        let Some(last) = turns.map(|e| e.path()).max() else {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (PathBuf, Checkpoints) {
        let root =
            std::env::temp_dir().join(format!("veloce-checkpoint-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let cp = Checkpoints::new(&root, Path::new("/workspace"));
        (root, cp)
    }

    /// Names of the turn directories, oldest first.
    fn turns(cp: &Checkpoints) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&cp.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn turn_at(nanos: u128) -> String {
        format!("{nanos:024}")
    }

    #[test]
    fn keeps_only_the_newest_turns() {
        let (root, cp) = setup("count");
        let file = root.join("f.txt");
        let base = now_nanos();
        let total = MAX_TURNS + 10;
        for i in 0..total {
            cp.write(&turn_at(base + i as u128), &file, b"x").unwrap();
        }
        let kept = turns(&cp);
        assert_eq!(kept.len(), MAX_TURNS);
        assert_eq!(kept[0], turn_at(base + 10));
        assert_eq!(kept.last().unwrap(), &turn_at(base + total as u128 - 1));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn removes_a_turn_older_than_30_days() {
        let (root, cp) = setup("age");
        let file = root.join("f.txt");
        let old = now_nanos() - MAX_AGE_NANOS - 1_000_000_000;
        cp.write(&turn_at(old), &file, b"a").unwrap();
        let recent = turn_at(now_nanos());
        cp.write(&recent, &file, b"b").unwrap();
        assert_eq!(turns(&cp), vec![recent]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn undo_works_after_purge() {
        let (root, cp) = setup("undo");
        let file = root.join("f.txt");
        fs::write(&file, b"zero").unwrap();
        // An old turn changes the file; the purge of the next turn removes it.
        let old = now_nanos() - MAX_AGE_NANOS - 1_000_000_000;
        cp.write(&turn_at(old), &file, b"one").unwrap();
        cp.write(&turn_at(now_nanos()), &file, b"two").unwrap();
        assert_eq!(turns(&cp).len(), 1);

        let undone = cp.undo().unwrap().unwrap();
        assert_eq!(undone.restored, vec![file.clone()]);
        assert_eq!(fs::read(&file).unwrap(), b"one");
        assert!(turns(&cp).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn newest_turn_is_kept_even_if_old() {
        let (root, cp) = setup("newest");
        let file = root.join("f.txt");
        fs::write(&file, b"zero").unwrap();
        let old = now_nanos() - MAX_AGE_NANOS - 1_000_000_000;
        cp.write(&turn_at(old), &file, b"one").unwrap();
        assert_eq!(turns(&cp).len(), 1);

        cp.undo().unwrap().unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"zero");
        fs::remove_dir_all(&root).unwrap();
    }
}
