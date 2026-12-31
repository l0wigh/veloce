//! Copy of files before writing, for `veloce undo`.

use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    /// Turns undone in part: the originals of the files that were left alone.
    kept: PathBuf,
}

/// Most recent turns kept per workspace; older ones are purged.
const MAX_TURNS: usize = 50;
/// Turns older than this are purged (30 days, in nanoseconds).
const MAX_AGE_NANOS: u128 = 30 * 24 * 3600 * 1_000_000_000;

#[derive(Debug, Default, PartialEq)]
pub struct Undone {
    pub restored: Vec<PathBuf>,
    /// Modified since by someone else: left as they are.
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, PartialEq)]
pub struct Skipped {
    pub path: PathBuf,
    /// Where its content from before the turn is kept, if it had one.
    pub copy: Option<PathBuf>,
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

/// Held while a file is written and recorded. The bots of a turn record under the
/// same one: never two entries with the same number.
fn recording() -> MutexGuard<'static, ()> {
    static RECORDING: Mutex<()> = Mutex::new(());
    RECORDING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Extended attributes, access lists among them: a new file would not have them.
#[cfg(target_os = "linux")]
fn has_attributes(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a valid C string; with a size of zero nothing is written.
    unsafe { libc::listxattr(path.as_ptr(), std::ptr::null_mut(), 0) > 0 }
}

#[cfg(not(target_os = "linux"))]
fn has_attributes(_: &Path) -> bool {
    false
}

/// Puts `content` in `path` in one step: written aside then renamed, so that a
/// full disk leaves the file as it was. Written in place where a new file would
/// differ by more than its content (other links, owner, attributes) or cannot
/// be created.
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let old = match fs::symlink_metadata(path) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if let Some(old) = &old {
        if !old.is_file() || old.nlink() != 1 || has_attributes(path) {
            return fs::write(path, content);
        }
        // A file that may not be written stays so, whatever its folder allows.
        fs::OpenOptions::new().write(true).open(path)?;
    }
    let aside = path.with_file_name(format!(".veloce-{}-{}.tmp", std::process::id(), turn_id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    if old.is_some() {
        options.mode(0o600);
    }
    let mut file = match options.open(&aside) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return fs::write(path, content),
        Err(e) => return Err(e),
    };
    // `false`: this file cannot take the place of the old one.
    let mut fill = || -> io::Result<bool> {
        if let Some(old) = &old {
            let new = file.metadata()?;
            if (new.uid(), new.gid()) != (old.uid(), old.gid()) {
                return Ok(false);
            }
            file.set_permissions(fs::Permissions::from_mode(old.mode() & 0o777))?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        match fs::rename(&aside, path) {
            // A file mounted alone, as in a container.
            Err(e) if e.kind() == io::ErrorKind::ResourceBusy => Ok(false),
            renamed => renamed.map(|()| true),
        }
    };
    let filled = fill();
    if !matches!(filled, Ok(true)) {
        let _ = fs::remove_file(&aside);
    }
    match filled? {
        true => Ok(()),
        false => fs::write(path, content),
    }
}

/// Whether `path` is as it was before a turn: this content, or no file.
fn is_as_before(path: &Path, before: Option<&[u8]>) -> bool {
    match before {
        Some(content) => fs::read(path).is_ok_and(|now| now == content),
        None => {
            matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
        }
    }
}

/// What the entry `file` kept of its path; `None` if there was no file.
fn before(file: &Path, entry: &Entry) -> io::Result<Option<Vec<u8>>> {
    let old = file.with_extension("old");
    entry.existed.then(|| fs::read(old)).transpose()
}

impl Checkpoints {
    pub fn new(global: &Path, workspace: &Path) -> Self {
        let all = global.join("checkpoints");
        let name = format!("{:016x}", hash(workspace));
        Self {
            kept: all.join(format!("{name}.kept")),
            dir: all.join(name),
        }
    }

    /// Removes the turns of `dir` beyond `MAX_TURNS` and those older than
    /// `MAX_AGE_NANOS`. The newest one always stays, so that `undo` still has
    /// something to revert, and so does `current`, about to be written: a long
    /// turn may be older than all of them.
    fn purge(dir: &Path, current: &str) -> io::Result<()> {
        let mut turns: Vec<(u128, PathBuf)> = fs::read_dir(dir)?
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
            if (too_many || too_old) && !path.ends_with(current) {
                fs::remove_dir_all(path)?;
            }
        }
        Ok(())
    }

    /// Writes `content` after keeping the previous state.
    pub fn write(&self, turn: &str, path: &Path, content: &[u8]) -> io::Result<()> {
        self.write_alone(&recording(), turn, path, content)
    }

    /// Writes what `next` makes of the file. No other write comes between what
    /// it reads and what is written, which would be lost.
    pub fn change(
        &self,
        turn: &str,
        path: &Path,
        next: impl FnOnce() -> Result<String, String>,
    ) -> Result<(), String> {
        let alone = recording();
        self.write_alone(&alone, turn, path, next()?.as_bytes())
            .map_err(|e| e.to_string())
    }

    fn write_alone(
        &self,
        _alone: &MutexGuard<'static, ()>,
        turn: &str,
        path: &Path,
        content: &[u8],
    ) -> io::Result<()> {
        let dir = self.dir.join(turn);
        let new_turn = !dir.exists();
        private_dir(&dir)?;
        if new_turn {
            // Best effort: a failed purge must never fail the write.
            let _ = Self::purge(&self.dir, turn);
            let _ = Self::purge(&self.kept, turn);
        }
        let n = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .count();
        let entry = dir.join(format!("{n:05}.json"));
        let written = Self::record(&entry, path, content);
        if written.is_err() && !entry.exists() {
            let _ = fs::remove_file(entry.with_extension("old"));
            let _ = fs::remove_file(entry.with_extension("new"));
            // Only goes if it is empty: a turn without a write is nothing to undo.
            let _ = fs::remove_dir(&dir);
        }
        written
    }

    /// Keeps the state of `path` under the name of `entry`, then writes. After a
    /// failure the entry only stays if the file was changed all the same.
    fn record(entry: &Path, path: &Path, content: &[u8]) -> io::Result<()> {
        let state = Entry {
            path: path.to_owned(),
            existed: path.exists(),
        };
        if state.existed {
            fs::copy(path, entry.with_extension("old"))?;
        }
        fs::write(entry.with_extension("new"), content)?;
        let json = serde_json::to_vec(&state)?;
        let written = fs::write(entry, json).and_then(|()| {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            replace(path, content)
        });
        if written.is_err()
            && before(entry, &state).is_ok_and(|old| is_as_before(path, old.as_deref()))
        {
            let _ = fs::remove_file(entry);
        }
        written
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
        let mut files: Vec<PathBuf> = fs::read_dir(&last)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        let entries = files
            .into_iter()
            .map(|file| Ok((serde_json::from_slice(&fs::read(&file)?)?, file)))
            .collect::<io::Result<Vec<(Entry, PathBuf)>>>()?;

        // Where the turn goes if a file is left alone. A turn that wrote again after
        // a first undo has its place taken: it gets a new one.
        let turn = last.file_name().unwrap_or_default();
        let aside = match self.kept.join(turn) {
            taken if taken.exists() => self.kept.join(turn_id()),
            free => free,
        };
        let mut undone = Undone::default();
        for (entry, file) in entries.iter().rev() {
            // The first write of the turn to this file kept its original.
            let first = entries.iter().find(|(e, _)| e.path == entry.path);
            let (first, original) = first.map_or((entry, file), |(e, f)| (e, f));
            let content = before(original, first)?;
            let is_back = || is_as_before(&entry.path, content.as_deref());
            if !is_back() {
                let written = fs::read(file.with_extension("new"))?;
                if !fs::read(&entry.path).is_ok_and(|now| now == written) {
                    if undone.skipped.iter().all(|s| s.path != entry.path) {
                        undone.skipped.push(Skipped {
                            path: entry.path.clone(),
                            copy: kept_copy(&aside, first, original),
                        });
                    }
                    continue;
                }
                match before(file, entry)? {
                    Some(content) => replace(&entry.path, &content)?,
                    None => fs::remove_file(&entry.path)?,
                }
                undone.restored.push(entry.path.clone());
            }
            // A later write may have been undone already, by an undo cut short.
            if is_back() {
                undone.skipped.retain(|s| s.path != entry.path);
            }
        }
        // Out of the way in both cases: the next undo is for the turn before.
        if undone.skipped.iter().any(|s| s.copy.is_some()) {
            private_dir(&self.kept)?;
            fs::rename(&last, &aside)?;
        } else {
            fs::remove_dir_all(&last)?;
        }
        Ok(Some(undone))
    }
}

/// Where the original of an entry will be, once its turn is in `aside`.
fn kept_copy(aside: &Path, entry: &Entry, file: &Path) -> Option<PathBuf> {
    let copy = aside.join(file.file_name()?).with_extension("old");
    entry.existed.then_some(copy)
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

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Number of files in the folder of `path`, itself included.
    fn beside(path: &Path) -> usize {
        fs::read_dir(path.parent().unwrap()).unwrap().count()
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
    fn a_long_turn_still_writes_after_many_newer_ones() {
        let (root, cp) = setup("long");
        let file = root.join("f.txt");
        let base = now_nanos();
        for i in 1..=MAX_TURNS {
            cp.write(&turn_at(base + i as u128), &file, b"x").unwrap();
        }
        cp.write(&turn_at(base), &file, b"late").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"late");
        assert!(turns(&cp).contains(&turn_at(base)));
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

    #[test]
    fn a_write_replaces_the_file_whole_and_keeps_its_rights() {
        let (root, cp) = setup("rights");
        let folder = root.join("work");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("run.sh");
        for rights in [0o755, 0o600, 0o644] {
            fs::write(&file, b"old").unwrap();
            set_mode(&file, rights);
            let opened = fs::File::open(&file).unwrap();
            cp.write(&turn_id(), &file, b"new").unwrap();
            assert_eq!(fs::read(&file).unwrap(), b"new");
            assert_eq!(mode(&file), rights);
            // What was open still reads the old content: nothing was truncated.
            assert_eq!(io::read_to_string(opened).unwrap(), "old");
            cp.undo().unwrap().unwrap();
            assert_eq!(fs::read(&file).unwrap(), b"old");
            assert_eq!(mode(&file), rights);
        }
        assert_eq!(beside(&file), 1);
        // A new file has the usual rights.
        let (plain, new) = (folder.join("plain"), folder.join("new"));
        fs::write(&plain, b"").unwrap();
        cp.write("t", &new, b"x").unwrap();
        assert_eq!(mode(&new), mode(&plain));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_file_and_nothing_to_undo() {
        let (root, cp) = setup("failed");
        let folder = root.join("work");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("f.txt");
        fs::write(&file, b"one").unwrap();
        cp.write("a", &file, b"two").unwrap();
        set_mode(&file, 0o444);
        // Root writes anywhere.
        if fs::OpenOptions::new().write(true).open(&file).is_err() {
            assert!(cp.write("b", &file, b"three").is_err());
            assert_eq!(fs::read(&file).unwrap(), b"two");
            assert_eq!(beside(&file), 1);
            assert_eq!(turns(&cp), vec!["a"]);
        }
        // A folder stands where the file should go.
        assert!(cp.write("c", &folder, b"x").is_err());
        assert_eq!(turns(&cp), vec!["a"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The limit on the size of a file stands for the space left on the disk.
    #[test]
    fn a_full_disk_leaves_the_original() {
        let (root, _) = setup("full");
        let file = root.join("f.txt");
        fs::write(&file, b"original").unwrap();
        let limited = "trap '' XFSZ; ulimit -f 8; \
                       exec \"$0\" --exact checkpoint::tests::past_the_limit --ignored";
        let run = std::process::Command::new("sh")
            .args(["-c", limited])
            .arg(std::env::current_exe().unwrap())
            .env("VELOCE_TEST_FILE", &file)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && said.contains("1 passed"), "{said}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "run by a_full_disk_leaves_the_original, under its limit"]
    fn past_the_limit() {
        let Some(file) = std::env::var_os("VELOCE_TEST_FILE").map(PathBuf::from) else {
            return;
        };
        assert!(replace(&file, &vec![b'x'; 1_000_000]).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"original");
        assert_eq!(beside(&file), 1);
    }

    #[test]
    fn a_file_with_two_links_keeps_them() {
        let (root, cp) = setup("links");
        let (file, other) = (root.join("a"), root.join("b"));
        fs::write(&file, b"old").unwrap();
        fs::hard_link(&file, &other).unwrap();
        cp.write("1", &file, b"new").unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"new");
        cp.undo().unwrap().unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"old");
        // Through a symbolic link, the file it leads to.
        let (target, link) = (root.join("target"), root.join("link"));
        fs::write(&target, b"old").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        cp.write("2", &link, b"by link").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"by link");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_closed_to_new_files_is_written_in_place() {
        let (root, cp) = setup("closed");
        let folder = root.join("work");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("f");
        fs::write(&file, b"old").unwrap();
        set_mode(&folder, 0o555);
        cp.write("1", &file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        set_mode(&folder, 0o755);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_original_of_a_skipped_file_is_kept_and_the_next_undo_goes_on() {
        let (root, cp) = setup("skipped");
        let (file, other) = (root.join("f"), root.join("g"));
        fs::write(&file, b"zero").unwrap();
        fs::write(&other, b"zero").unwrap();
        let now = now_nanos();
        cp.write(&turn_at(now - 1), &other, b"one").unwrap();
        cp.write(&turn_at(now), &file, b"two").unwrap();
        cp.write(&turn_at(now), &file, b"three").unwrap();
        fs::write(&file, b"by hand").unwrap();

        let undone = cp.undo().unwrap().unwrap();
        assert!(undone.restored.is_empty());
        assert_eq!(undone.skipped.len(), 1);
        assert_eq!(undone.skipped[0].path, file);
        assert_eq!(fs::read(&file).unwrap(), b"by hand");
        // The content from before the turn, not from before its last write.
        let copy = undone.skipped[0].copy.clone().unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"zero");

        let undone = cp.undo().unwrap().unwrap();
        assert_eq!(undone.restored, vec![other.clone()]);
        assert_eq!(cp.undo().unwrap(), None);
        assert!(copy.exists());

        // They are purged like the turns.
        let old = cp.kept.join(turn_at(1));
        fs::create_dir_all(&old).unwrap();
        cp.write(&turn_id(), &other, b"x").unwrap();
        assert!(!old.exists() && copy.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    /// `veloce undo` may run while the turn goes on.
    #[test]
    fn a_turn_that_wrote_again_after_its_undo_is_undone_again() {
        let (root, cp) = setup("again");
        let turn = turn_id();
        let mut copies = Vec::new();
        for name in ["a", "b"] {
            let file = root.join(name);
            fs::write(&file, name).unwrap();
            cp.write(&turn, &file, b"bot").unwrap();
            fs::write(&file, b"by hand").unwrap();
            let undone = cp.undo().unwrap().unwrap();
            copies.push(undone.skipped[0].copy.clone().unwrap());
        }
        assert_eq!(fs::read(&copies[0]).unwrap(), b"a");
        assert_eq!(fs::read(&copies[1]).unwrap(), b"b");
        assert_eq!(cp.undo().unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_already_as_before_is_not_skipped() {
        let (root, cp) = setup("already");
        let (file, new) = (root.join("f"), root.join("new"));
        fs::write(&file, b"zero").unwrap();
        cp.write("1", &file, b"one").unwrap();
        cp.write("1", &file, b"two").unwrap();
        cp.write("1", &new, b"x").unwrap();
        fs::write(&file, b"zero").unwrap();
        fs::remove_file(&new).unwrap();
        assert_eq!(cp.undo().unwrap(), Some(Undone::default()));
        assert!(!cp.kept.exists());
        // An undo stopped between the two writes of a file ends its work.
        cp.write("2", &file, b"one").unwrap();
        cp.write("2", &file, b"two").unwrap();
        fs::write(&file, b"one").unwrap();
        let undone = cp.undo().unwrap().unwrap();
        assert_eq!(undone.restored, vec![file.clone()]);
        assert!(undone.skipped.is_empty());
        assert_eq!(fs::read(&file).unwrap(), b"zero");
        fs::remove_dir_all(&root).unwrap();
    }
}
