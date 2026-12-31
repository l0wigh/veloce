use std::process::Command;

use super::*;

/// A folder of its own, its private folder beside it.
struct Folder {
    base: PathBuf,
    root: PathBuf,
}

impl Folder {
    fn new(name: &str) -> Self {
        let base =
            std::env::temp_dir().join(format!("veloce-changes-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("work")).unwrap();
        fs::create_dir_all(base.join("private")).unwrap();
        let base = base.canonicalize().unwrap();
        let root = base.join("work");
        Self { base, root }
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn tracker(&self, limits: Limits) -> Tracker {
        Tracker::new(&self.base.join("private"), &self.root, limits)
    }

    fn sh(&self, line: &str) {
        let done = Command::new("sh")
            .args(["-c", line])
            .current_dir(&self.root)
            .status()
            .unwrap();
        assert!(done.success(), "{line}");
    }

    /// What `line` changed, run as a call of its own.
    fn run(&self, tracker: &Tracker, line: &str) -> Changes {
        let call = tracker.begin().unwrap();
        self.sh(line);
        tracker.end(call).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// `path kind +a -r why`
fn said(changes: &Changes) -> Vec<String> {
    changes
        .files
        .iter()
        .map(|f| {
            let why = f.why_no_diff.map_or(String::new(), |w| format!(" {w:?}"));
            format!("{} {:?} +{} -{}{why}", f.path, f.kind, f.added, f.removed)
        })
        .collect()
}

#[test]
fn sed_creation_deletion_and_renaming() {
    let folder = Folder::new("basic");
    folder.write("a.txt", "one\ntwo\n");
    folder.write("old.txt", "same\n");
    let tracker = folder.tracker(LIMITS);
    let changes = folder.run(&tracker, "sed -i s/two/2/ a.txt");
    assert_eq!(said(&changes), ["a.txt Modified +1 -1"]);
    assert_eq!(
        changes.files[0].diff.as_deref(),
        Some("@@ -1,2 +1,2 @@\n one\n-two\n+2\n")
    );
    assert!(!changes.shared);
    let changes = folder.run(
        &tracker,
        "mkdir d && echo x > d/new && mv old.txt moved.txt",
    );
    assert_eq!(
        said(&changes),
        [
            "d/new Created +1 -0",
            "moved.txt Created +1 -0",
            "old.txt Deleted +0 -1"
        ]
    );
    assert_eq!(
        said(&folder.run(&tracker, "rm -r d")),
        ["d/new Deleted +0 -1"]
    );
    // Nothing done, or only touched: nothing said.
    assert!(
        folder
            .run(&tracker, "touch a.txt; cat a.txt >/dev/null")
            .files
            .is_empty()
    );
}

#[test]
fn a_rewrite_of_the_same_size_within_the_same_second_is_seen() {
    let folder = Folder::new("racy");
    folder.write("a", "aaaa\n");
    let tracker = folder.tracker(LIMITS);
    for word in ["bbbb", "cccc", "dddd", "eeee", "ffff"] {
        let changes = folder.run(&tracker, &format!("echo {word} > a"));
        assert_eq!(said(&changes), ["a Modified +1 -1"], "{word}");
    }
}

#[test]
fn what_cannot_or_must_not_be_shown_is_listed_with_why() {
    let folder = Folder::new("why");
    let tracker = folder.tracker(Limits {
        file: 100,
        ..LIMITS
    });
    let changes = folder.run(
        &tracker,
        "printf 'a\\0b' > bin; head -c 200 /dev/zero > big; echo KEY=1 > .env; echo k > k.pem",
    );
    assert_eq!(
        said(&changes),
        [
            ".env Created +0 -0 Sensitive",
            "big Created +0 -0 Large",
            "bin Created +0 -0 Binary",
            "k.pem Created +0 -0 Sensitive",
        ]
    );
    assert!(changes.files.iter().all(|f| f.diff.is_none()));
    // The secrets were never copied.
    let store = fs::read_dir(&tracker.store).map_or(0, |d| d.count());
    assert_eq!(store, 0);
}

#[test]
fn excluded_folders_and_links_are_not_looked_at_nested_repositories_are() {
    let folder = Folder::new("excluded");
    folder.write("repo/.git/HEAD", "ref\n");
    folder.write("repo/a", "1\n");
    let tracker = folder.tracker(LIMITS);
    let changes = folder.run(
        &tracker,
        "mkdir node_modules target dist && echo > node_modules/x && echo > target/y && echo > dist/z \
         && echo 2 > repo/a && echo ref2 > repo/.git/HEAD && ln -s repo link",
    );
    assert_eq!(said(&changes), ["repo/a Modified +1 -1"]);
}

#[test]
fn a_human_change_between_calls_is_not_the_bot_s() {
    let folder = Folder::new("human");
    folder.write("a", "1\n");
    let tracker = folder.tracker(LIMITS);
    assert!(folder.run(&tracker, "true").files.is_empty());
    folder.write("a", "human\n");
    folder.write("b", "human\n");
    let changes = folder.run(&tracker, "echo bot >> a");
    assert_eq!(said(&changes), ["a Modified +1 -0"]);
    assert_eq!(
        changes.files[0].diff.as_deref(),
        Some("@@ -1,1 +1,2 @@\n human\n+bot\n")
    );
}

#[test]
fn calls_at_the_same_time_announce_each_change_once() {
    let folder = Folder::new("shared");
    let tracker = folder.tracker(LIMITS);
    let long = tracker.begin().unwrap();
    folder.sh("echo 1 > by_long");
    // The listing of another call must not swallow the work of this one.
    let short = tracker.begin().unwrap();
    folder.sh("echo 2 > by_short");
    let first = tracker.end(short).unwrap();
    assert_eq!(said(&first), ["by_short Created +1 -0"]);
    assert!(first.shared);
    folder.sh("echo 3 > later");
    let second = tracker.end(long).unwrap();
    assert_eq!(
        said(&second),
        ["by_long Created +1 -0", "later Created +1 -0"]
    );
    assert!(second.shared);
    // Alone again.
    assert!(!folder.run(&tracker, "echo 4 > alone").shared);
}

#[test]
fn a_file_changed_twice_in_a_call_is_compared_with_its_start() {
    let folder = Folder::new("twice");
    folder.write("a", "start\n");
    let tracker = folder.tracker(LIMITS);
    let long = tracker.begin().unwrap();
    folder.sh("echo middle > a; echo x > gone");
    let other = tracker.begin().unwrap();
    tracker.forget(other);
    folder.sh("echo end > a; rm gone");
    let changes = tracker.end(long).unwrap();
    assert_eq!(said(&changes), ["a Modified +1 -1"]);
    assert_eq!(
        changes.files[0].diff.as_deref(),
        Some("@@ -1,1 +1,1 @@\n-start\n+end\n")
    );
}

#[test]
fn a_write_of_the_tool_is_told_once() {
    let folder = Folder::new("write");
    folder.write("a", "1\n");
    let tracker = folder.tracker(LIMITS);
    let long = tracker.begin().unwrap();
    let name = tracker.name(&folder.root.join("a")).unwrap();
    let before = tracker.begin_file(&name);
    folder.write("a", "2\n");
    let written = tracker.end_file(&name, Some(before)).unwrap();
    assert_eq!(said(&written), ["a Modified +1 -1"]);
    assert!(written.shared);
    assert!(tracker.end(long).unwrap().files.is_empty());
    // Outside the folder or excluded: not followed.
    assert!(tracker.name(&folder.base.join("elsewhere")).is_none());
    assert!(tracker.name(&folder.root.join("target/x")).is_none());
}

#[test]
fn a_write_before_the_folder_was_listed() {
    let folder = Folder::new("first");
    folder.write("a", "1\n");
    folder.write("b", "untouched\n");
    let tracker = folder.tracker(LIMITS);
    let before = tracker.begin_file("a");
    folder.write("a", "2\n");
    let written = tracker.end_file("a", Some(before)).unwrap();
    assert_eq!(said(&written), ["a Modified +1 -1"]);
    assert_eq!(
        said(&folder.run(&tracker, "echo 3 > a")),
        ["a Modified +1 -1"]
    );
}

#[test]
fn the_limits_of_a_call_and_of_the_copies() {
    let folder = Folder::new("limits");
    folder.write("first", "kept\n");
    let tracker = folder.tracker(Limits {
        files: 1,
        listed: 3,
        diff: 30,
        diffs: 40,
        ..LIMITS
    });
    // One content only is kept: the others have no diff once changed.
    let changes = folder.run(&tracker, "for i in 1 2 3 4 5; do echo $i > n$i; done");
    assert_eq!(changes.files.len(), 3);
    assert_eq!(changes.more, 2);
    assert!(
        changes
            .files
            .iter()
            .all(|f| f.why_no_diff == Some(NoDiff::Unknown))
    );

    let folder = Folder::new("limits-diff");
    let tracker = folder.tracker(Limits {
        diff: 30,
        diffs: 40,
        ..LIMITS
    });
    let changes = folder.run(&tracker, "seq 100 > a; seq 100 > b");
    assert_eq!(
        said(&changes),
        ["a Created +100 -0 Large", "b Created +100 -0 Large"]
    );
    let first = changes.files[0].diff.as_ref().unwrap();
    assert!(first.len() <= 30 && first.ends_with('\n'), "{first:?}");
    assert!(changes.files[1].diff.is_none());

    let folder = Folder::new("limits-entries");
    let tracker = folder.tracker(Limits {
        entries: 2,
        ..LIMITS
    });
    folder.sh("echo x > 1; echo y > 2; echo z > 3");
    assert!(tracker.begin().is_none());
    assert!(!tracker.store.exists());
    // Not listed again, even smaller; `write` still says what it wrote.
    folder.sh("rm 2 3");
    assert!(tracker.begin().is_none());
    let before = tracker.begin_file("1");
    folder.write("1", "w\n");
    let changes = tracker.end_file("1", Some(before)).unwrap();
    assert_eq!(said(&changes), ["1 Modified +1 -1"]);
}

#[test]
fn a_start_removes_what_no_followed_folder_uses() {
    let folder = Folder::new("sweep");
    folder.write("a", "1\n");
    let private = folder.base.join("private");
    let used = tracker(&private, &folder.root);
    folder.run(&used, "true");
    let old = private.join(DIR).join("0123456789abcdef");
    private_dir(&old).unwrap();
    fs::write(old.join("blob"), "x").unwrap();
    sweep(&private);
    assert!(!old.exists());
    assert_eq!(fs::read_dir(&used.store).unwrap().count(), 1);
}

#[test]
fn old_contents_go_and_what_an_earlier_run_kept_is_removed() {
    let folder = Folder::new("store");
    folder.write("a", "1\n");
    folder.write("b", "1\n");
    let tracker = folder.tracker(LIMITS);
    private_dir(&tracker.store).unwrap();
    fs::write(tracker.store.join("stale"), "x").unwrap();
    let blobs = || fs::read_dir(&tracker.store).unwrap().count();
    folder.run(&tracker, "true");
    assert_eq!(blobs(), 1);
    folder.run(&tracker, "echo 2 > a");
    assert_eq!(blobs(), 2);
    folder.run(&tracker, "rm a b");
    assert_eq!(blobs(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        folder.run(&tracker, "echo 3 > c");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&tracker.store), 0o700);
        let blob = fs::read_dir(&tracker.store)
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(mode(&blob.path()), 0o600);
    }
}

/// A `write` stopped while it waits for its turn to look at the file.
#[tokio::test]
async fn a_write_given_up_before_it_starts_does_not_hide_the_file() {
    let folder = Folder::new("given-up");
    folder.write("a", "one\n");
    let private = folder.base.join("private");
    let context = veloce_tools::Context {
        checkpoints: veloce_policy::Checkpoints::new(&private, &folder.root),
        private: private.clone(),
        workspace: folder.root.clone(),
        limits: veloce_tools::Limits::default(),
    };
    let (events, _received) = tokio::sync::mpsc::channel(8);
    let tracker = tracker(&private, &folder.root);
    {
        let path = folder.root.join("a");
        let mut start = Box::pin(FileWatch::start(&context, &path, &events, 1, "c"));
        let busy = tracker.state();
        let mut nobody = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(start.as_mut().poll(&mut nobody).is_pending());
        // Under way, and held by the lock.
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(start);
        drop(busy);
    }
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        if Arc::strong_count(&tracker) <= 2 && tracker.state().writing.is_empty() {
            break;
        }
    }
    assert!(tracker.state().writing.is_empty());
    assert_eq!(
        said(&folder.run(&tracker, "echo two > a")),
        ["a Modified +1 -1"]
    );
}
