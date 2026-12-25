//! What calls really changed in the working folder, whatever tool made the
//! change. The folder is listed before and after a call that may write, and
//! compared: commands are never analysed.
//!
//! One [`Tracker`] per folder, shared by all the bots and conversations of the
//! process: a change is announced once. It holds the list of the files with
//! what tells them apart, and keeps the content of the small text ones on disk,
//! named after their hash, under the private folder of veloce.
//!
//! Nothing here fails a call: what cannot be read is left out or said unknown.
//!
//! Not seen: what is written outside the folder, what is excluded
//! ([`EXCLUDED`]), and what a `keep` process writes after its launch.

mod diff;
mod watch;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};
use veloce_policy::is_secret;
use veloce_proto::{ChangeKind, FileChange, NoDiff};

pub(crate) use watch::{FileWatch, Watch};

/// Folders (and files) of these names are not looked at.
const EXCLUDED: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".target-tests",
    "dist",
    ".venv",
    "__pycache__",
    ".cache",
];
/// Where the contents are kept, in the private folder.
pub(crate) const DIR: &str = "snapshots";

#[derive(Clone, Copy)]
struct Limits {
    /// Larger files are listed without their content.
    file: u64,
    /// Contents kept: how many files, and how many bytes.
    files: usize,
    bytes: u64,
    /// Past this many files the folder is not followed at all.
    entries: usize,
    /// Per diff, per call, and files listed per call.
    diff: usize,
    diffs: usize,
    listed: usize,
}

const LIMITS: Limits = Limits {
    file: 256 * 1024,
    files: 30_000,
    bytes: 300 << 20,
    entries: 100_000,
    diff: 64 * 1024,
    diffs: 512 * 1024,
    listed: 200,
};
/// Old contents held in memory for one call still running.
const HELD: usize = 16 << 20;
/// A file changed this short a time before it was read may change again with
/// the same size and the same times: it is read again the next time.
const RACY_NANOS: i128 = 100_000_000;

type Hash = [u8; 32];

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    size: u64,
    mtime: i128,
    ctime: i128,
    inode: u64,
    mode: u32,
}

impl Stamp {
    #[cfg(unix)]
    fn of(meta: &Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        let nanos = |s: i64, n: i64| i128::from(s) * 1_000_000_000 + i128::from(n);
        Self {
            size: meta.len(),
            mtime: nanos(meta.mtime(), meta.mtime_nsec()),
            ctime: nanos(meta.ctime(), meta.ctime_nsec()),
            inode: meta.ino(),
            mode: meta.mode(),
        }
    }

    #[cfg(not(unix))]
    fn of(meta: &Metadata) -> Self {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i128);
        Self {
            size: meta.len(),
            mtime,
            ctime: 0,
            inode: 0,
            mode: u32::from(meta.permissions().readonly()),
        }
    }
}

fn now_nanos() -> i128 {
    UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as i128)
}

/// What is known of the content of a file.
#[derive(Clone, Copy, PartialEq)]
enum Content {
    /// Kept on disk under this name.
    Text(Hash),
    Binary(Hash),
    Large,
    Sensitive,
    Unknown,
}

struct Entry {
    stamp: Stamp,
    racy: bool,
    content: Content,
}

/// A file as it was before a change not announced yet.
#[derive(Clone)]
enum Before {
    Absent,
    Text(Arc<str>, u32),
    Binary(Hash, u32),
    Large,
    Sensitive,
    Unknown,
}

/// A call under way, and what was found for it before its end.
#[derive(Default)]
struct Pending {
    changes: BTreeMap<String, Before>,
    held: usize,
    shared: bool,
}

impl Pending {
    /// The first state known of a file is the one the call started from.
    fn add(&mut self, path: &str, before: &Before) {
        if self.changes.contains_key(path) {
            return;
        }
        let mut before = before.clone();
        if let Before::Text(text, _) = &before {
            if self.held + text.len() > HELD {
                before = Before::Unknown;
            } else {
                self.held += text.len();
            }
        }
        self.changes.insert(path.to_owned(), before);
    }
}

#[derive(Default)]
struct State {
    /// By path relative to the folder, with `/`.
    index: BTreeMap<String, Entry>,
    /// How many files have each kept content, and its size.
    blobs: HashMap<Hash, (usize, u64)>,
    bytes: u64,
    kept: usize,
    /// The whole folder has been listed once.
    listed: bool,
    /// Past [`Limits::entries`]: not listed again until the next start.
    too_large: bool,
    calls: BTreeMap<u64, Pending>,
    next: u64,
    /// Files being written by `write` or `edit`: a listing leaves them alone.
    writing: HashMap<String, usize>,
}

pub(crate) struct Tracker {
    root: PathBuf,
    /// The private folder of veloce, never listed.
    private: PathBuf,
    store: PathBuf,
    limits: Limits,
    state: Mutex<State>,
}

/// What a call changed.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    pub files: Vec<FileChange>,
    /// Files changed and not listed.
    pub more: u32,
    pub shared: bool,
}

/// By private folder, then working folder.
type Trackers = HashMap<(PathBuf, PathBuf), Arc<Tracker>>;
static TRACKERS: LazyLock<Mutex<Trackers>> = LazyLock::new(Mutex::default);

/// The tracker of a folder. `root` is canonical.
pub(crate) fn tracker(private: &Path, root: &Path) -> Arc<Tracker> {
    let mut all = TRACKERS.lock().unwrap_or_else(PoisonError::into_inner);
    all.entry((private.to_owned(), root.to_owned()))
        .or_insert_with(|| Arc::new(Tracker::new(private, root, LIMITS)))
        .clone()
}

/// Removes the contents kept for the folders this process does not follow: what
/// an earlier run left is of no use, everything is read again. For the start of
/// the server.
pub(crate) fn sweep(private: &Path) {
    let private = private
        .canonicalize()
        .unwrap_or_else(|_| private.to_owned());
    let all = TRACKERS.lock().unwrap_or_else(PoisonError::into_inner);
    let used: HashSet<&Path> = all.values().map(|t| t.store.as_path()).collect();
    for folder in fs::read_dir(private.join(DIR))
        .into_iter()
        .flatten()
        .flatten()
    {
        if !used.contains(folder.path().as_path()) {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn hex(hash: &[u8]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

impl Tracker {
    fn new(private: &Path, root: &Path, limits: Limits) -> Self {
        let private = private
            .canonicalize()
            .unwrap_or_else(|_| private.to_owned());
        let name = hex(&sha(root.as_os_str().as_encoded_bytes())[..8]);
        Self {
            root: root.to_owned(),
            store: private.join(DIR).join(name),
            private,
            limits,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The path under which a file of the folder is followed; `None` outside it
    /// or in what is excluded.
    fn name(&self, path: &Path) -> Option<String> {
        if path.starts_with(&self.private) && !self.root.starts_with(&self.private) {
            return None;
        }
        let rest = path.strip_prefix(&self.root).ok()?;
        let parts: Vec<_> = rest.iter().map(|p| p.to_string_lossy()).collect();
        let excluded = parts.iter().any(|p| EXCLUDED.contains(&p.as_ref()));
        (!parts.is_empty() && !excluded).then(|| parts.join("/"))
    }

    /// Brings the list up to date. Each change goes to one call under way, if
    /// there is one: `to`, else the oldest. `None`: the folder is too large.
    fn refresh(&self, state: &mut State, to: Option<u64>) -> Option<()> {
        if state.too_large {
            return None;
        }
        let to = to.or_else(|| state.calls.keys().next().copied());
        // What changed before the folder was ever listed is nobody's.
        let to = to.filter(|_| state.listed);
        let mut seen = HashSet::new();
        let walk = walkdir::WalkDir::new(&self.root)
            .same_file_system(true)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !(e.path() == self.private
                        || e.file_name()
                            .to_str()
                            .is_some_and(|n| EXCLUDED.contains(&n)))
            });
        for entry in walk.filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(name) = self.name(entry.path()) else {
                continue;
            };
            if seen.len() >= self.limits.entries {
                self.give_up(state);
                return None;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !state.writing.contains_key(&name) {
                self.look(state, &name, Some(&meta), to);
            }
            seen.insert(name);
        }
        let gone: Vec<String> = state
            .index
            .keys()
            .filter(|name| !seen.contains(*name) && !state.writing.contains_key(*name))
            .cloned()
            .collect();
        for name in gone {
            // A folder that could not be read is not a deletion.
            let meta = fs::symlink_metadata(self.root.join(&name));
            match meta {
                Ok(meta) if meta.is_file() => {}
                Ok(_) => self.look(state, &name, None, to),
                Err(e) if missing(&e) => self.look(state, &name, None, to),
                Err(_) => {}
            }
        }
        Some(())
    }

    /// The folder is too large: nothing of it is kept, and it is not listed at
    /// each call for nothing. `write` and `edit` are still followed.
    fn give_up(&self, state: &mut State) {
        state.too_large = true;
        state.listed = false;
        state.index.clear();
        state.blobs.clear();
        (state.bytes, state.kept) = (0, 0);
        let _ = fs::remove_dir_all(&self.store);
    }

    /// Compares one file with what was known of it, and keeps what it is now.
    fn look(&self, state: &mut State, name: &str, meta: Option<&Metadata>, to: Option<u64>) {
        let stamp = meta.map(Stamp::of);
        let old = state.index.get(name);
        if let (Some(old), Some(stamp)) = (old, stamp)
            && old.stamp == stamp
            && !old.racy
        {
            return;
        }
        if old.is_none() && stamp.is_none() {
            return;
        }
        // Read before the old content is let go of.
        let before = to.map(|_| self.before(old));
        let old = old.map(|e| (e.stamp, e.content));
        let entry = stamp.map(|stamp| {
            let had = old.and_then(|(_, content)| match content {
                Content::Text(hash) => Some(hash),
                _ => None,
            });
            let now = now_nanos();
            Entry {
                racy: now - stamp.ctime.max(stamp.mtime) < RACY_NANOS,
                content: self.read(state, name, stamp, had),
                stamp,
            }
        });
        let same = match (&old, &entry) {
            (Some((was, content)), Some(entry)) => {
                was.mode == entry.stamp.mode
                    && match content {
                        Content::Text(_) | Content::Binary(_) => *content == entry.content,
                        _ => *was == entry.stamp && *content == entry.content,
                    }
            }
            _ => false,
        };
        let replaced = match entry {
            Some(entry) => state.index.insert(name.to_owned(), entry),
            None => state.index.remove(name),
        };
        if let Some(Content::Text(hash)) = replaced.map(|e| e.content) {
            self.release(state, hash);
        }
        if !same
            && let (Some(to), Some(before)) = (to, before)
            && let Some(pending) = state.calls.get_mut(&to)
        {
            pending.add(name, &before);
        }
    }

    fn before(&self, entry: Option<&Entry>) -> Before {
        let Some(entry) = entry else {
            return Before::Absent;
        };
        let mode = entry.stamp.mode;
        match entry.content {
            Content::Text(hash) => self
                .kept(hash)
                .map_or(Before::Unknown, |text| Before::Text(text.into(), mode)),
            Content::Binary(hash) => Before::Binary(hash, mode),
            Content::Large => Before::Large,
            Content::Sensitive => Before::Sensitive,
            Content::Unknown => Before::Unknown,
        }
    }

    fn kept(&self, hash: Hash) -> Option<String> {
        fs::read_to_string(self.store.join(hex(&hash))).ok()
    }

    /// Reads a file and keeps its content if it may be. `had`: what it
    /// contained, which its new content replaces in the counts.
    fn read(&self, state: &mut State, name: &str, stamp: Stamp, had: Option<Hash>) -> Content {
        // Neither read nor copied.
        if is_secret(Path::new(name)) {
            return Content::Sensitive;
        }
        if stamp.size > self.limits.file {
            return Content::Large;
        }
        let full = had.is_none()
            && (state.kept >= self.limits.files || state.bytes + stamp.size > self.limits.bytes);
        if full {
            return Content::Unknown;
        }
        let mut bytes = Vec::new();
        let read = open(&self.root.join(name))
            .and_then(|f| f.take(self.limits.file + 1).read_to_end(&mut bytes));
        if read.is_err() {
            return Content::Unknown;
        }
        if bytes.len() as u64 > self.limits.file {
            return Content::Large;
        }
        let hash = sha(&bytes);
        if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
            return Content::Binary(hash);
        }
        if self.keep(hash, &bytes).is_err() {
            return Content::Unknown;
        }
        let size = bytes.len() as u64;
        let blob = state.blobs.entry(hash).or_insert((0, size));
        if blob.0 == 0 {
            state.bytes += size;
        }
        blob.0 += 1;
        state.kept += 1;
        Content::Text(hash)
    }

    fn keep(&self, hash: Hash, bytes: &[u8]) -> std::io::Result<()> {
        let path = self.store.join(hex(&hash));
        if fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
            return Ok(());
        }
        private_dir(&self.store)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        std::io::Write::write_all(&mut options.open(path)?, bytes)
    }

    fn release(&self, state: &mut State, hash: Hash) {
        let Some(blob) = state.blobs.get_mut(&hash) else {
            return;
        };
        blob.0 -= 1;
        state.kept -= 1;
        if blob.0 == 0 {
            state.bytes -= blob.1;
            state.blobs.remove(&hash);
            let _ = fs::remove_file(self.store.join(hex(&hash)));
        }
    }

    /// Lists the whole folder for the first time: what an earlier run kept and
    /// no file has any more is removed.
    fn list_once(&self, state: &mut State) -> Option<()> {
        if state.listed {
            return Some(());
        }
        self.refresh(state, None)?;
        state.listed = true;
        let used: HashSet<String> = state.blobs.keys().map(|h| hex(h)).collect();
        for file in fs::read_dir(&self.store).into_iter().flatten().flatten() {
            if !file.file_name().to_str().is_some_and(|n| used.contains(n)) {
                let _ = fs::remove_file(file.path());
            }
        }
        Some(())
    }

    /// A call starts: what changed until now is not its own. Its number, to
    /// give to [`Self::end`] or [`Self::forget`].
    fn begin(&self) -> Option<u64> {
        let state = &mut *self.state();
        if state.listed {
            self.refresh(state, None)?;
        } else {
            self.list_once(state)?;
        }
        state.next += 1;
        let shared = !state.calls.is_empty();
        for other in state.calls.values_mut() {
            other.shared = true;
        }
        let pending = Pending {
            shared,
            ..Pending::default()
        };
        state.calls.insert(state.next, pending);
        Some(state.next)
    }

    /// The end of a call: what changed during it and was not announced yet.
    fn end(&self, call: u64) -> Option<Changes> {
        let state = &mut *self.state();
        let listed = self.refresh(state, Some(call));
        let pending = state.calls.remove(&call)?;
        listed?;
        Some(self.changes(state, pending))
    }

    fn forget(&self, call: u64) {
        self.state().calls.remove(&call);
    }

    /// `write` or `edit` is about to write `name`.
    fn begin_file(&self, name: &str) -> Before {
        let state = &mut *self.state();
        if !state.writing.contains_key(name) {
            let to = state.calls.keys().next().copied();
            self.look_now(state, name, to.filter(|_| state.listed));
        }
        *state.writing.entry(name.to_owned()).or_default() += 1;
        self.before(state.index.get(name))
    }

    /// What it wrote; with `None`, the write is given up.
    fn end_file(&self, name: &str, before: Option<Before>) -> Option<Changes> {
        let state = &mut *self.state();
        if let Some(count) = state.writing.get_mut(name) {
            *count -= 1;
            if *count == 0 {
                state.writing.remove(name);
            }
        }
        // Given up: what may have been written is left to the next listing.
        let before = before?;
        self.look_now(state, name, None);
        let mut pending = Pending {
            shared: !state.calls.is_empty(),
            ..Pending::default()
        };
        pending.add(name, &before);
        Some(self.changes(state, pending))
    }

    fn look_now(&self, state: &mut State, name: &str, to: Option<u64>) {
        match fs::symlink_metadata(self.root.join(name)) {
            Ok(meta) if meta.is_file() => self.look(state, name, Some(&meta), to),
            Ok(_) => self.look(state, name, None, to),
            Err(e) if missing(&e) => self.look(state, name, None, to),
            Err(_) => {}
        }
    }

    fn changes(&self, state: &State, pending: Pending) -> Changes {
        let mut out = Changes {
            shared: pending.shared,
            ..Changes::default()
        };
        let mut room = self.limits.diffs;
        for (path, before) in pending.changes {
            let Some(mut change) = self.change(path, before, state) else {
                continue;
            };
            if out.files.len() >= self.limits.listed {
                out.more += 1;
                continue;
            }
            if let Some(text) = &mut change.diff {
                if text.len() > self.limits.diff {
                    let mut at = self.limits.diff;
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    // Whole lines only; `large` beside a diff says it is cut.
                    text.truncate(text[..at].rfind('\n').map_or(0, |i| i + 1));
                    change.why_no_diff = Some(NoDiff::Large);
                }
                if text.len() > room || text.is_empty() {
                    if !text.is_empty() {
                        change.why_no_diff = Some(NoDiff::Large);
                    }
                    change.diff = None;
                } else {
                    room -= text.len();
                }
            }
            out.files.push(change);
        }
        out
    }

    /// `None`: the file is as it was.
    fn change(&self, path: String, before: Before, state: &State) -> Option<FileChange> {
        let now = state.index.get(&path);
        let kind = match (&before, now) {
            (Before::Absent, None) => return None,
            (Before::Absent, Some(_)) => ChangeKind::Created,
            (_, None) => ChangeKind::Deleted,
            (before, Some(now)) => {
                let same = match (before, now.content) {
                    (Before::Text(text, mode), Content::Text(hash)) => {
                        sha(text.as_bytes()) == hash && *mode == now.stamp.mode
                    }
                    (Before::Binary(was, mode), Content::Binary(hash)) => {
                        *was == hash && *mode == now.stamp.mode
                    }
                    _ => false,
                };
                if same {
                    return None;
                }
                ChangeKind::Modified
            }
        };
        let content = now.map(|e| e.content);
        let why = if matches!(before, Before::Sensitive) || content == Some(Content::Sensitive) {
            Some(NoDiff::Sensitive)
        } else if matches!(before, Before::Large) || content == Some(Content::Large) {
            Some(NoDiff::Large)
        } else if matches!(before, Before::Binary(..))
            || matches!(content, Some(Content::Binary(_)))
        {
            Some(NoDiff::Binary)
        } else if matches!(before, Before::Unknown) || content == Some(Content::Unknown) {
            Some(NoDiff::Unknown)
        } else {
            None
        };
        let mut change = FileChange {
            path,
            kind,
            added: 0,
            removed: 0,
            diff: None,
            why_no_diff: why,
        };
        if why.is_none() {
            let old = match before {
                Before::Text(text, _) => Some(text),
                _ => Some("".into()),
            };
            let new = match content {
                Some(Content::Text(hash)) => self.kept(hash),
                _ => Some(String::new()),
            };
            match (old, new) {
                (Some(old), Some(new)) => {
                    let diff = diff::unified(&old, &new);
                    (change.added, change.removed) = (diff.added, diff.removed);
                    change.diff = Some(diff.text);
                }
                _ => change.why_no_diff = Some(NoDiff::Unknown),
            }
        }
        Some(change)
    }
}

fn missing(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Never waits on what replaced the file since it was listed (a pipe), and
/// never follows a link.
fn open(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    options.open(path)
}

#[cfg(test)]
mod tests;
