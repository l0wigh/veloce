//! `fs.complete`: the files and folders an interface may suggest after `@`.
//!
//! Everything is decided here, never by the interface: a path stays under the
//! root once links are followed, and secrets, hidden folders and the Veloce
//! directory are never given. A missing path and a refused one get the same,
//! empty, answer.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use veloce_policy::{is_secret, resolve};
use veloce_proto::Completion;

/// Suggestions given at most.
pub const MAX_RESULTS: usize = 50;
/// Depth of the search by name; entries read at most, and time allowed.
const MAX_DEPTH: usize = 8;
const MAX_SCANNED: usize = 20_000;
const BUDGET: Duration = Duration::from_millis(200);
/// Not suggested, but listed when the typed path goes into them.
const NOISY: &[&str] = &["target", "node_modules", "dist"];
/// Lines of `.gitignore` read.
const MAX_RULES: usize = 1_000;

/// One line of the `.gitignore` of the root: no negation, no `**` rules.
struct Rule {
    pattern: String,
    /// Has a `/` inside: matched against the whole path, not the name.
    anchored: bool,
    dirs_only: bool,
}

pub struct Walk {
    /// Canonical.
    root: PathBuf,
    /// The Veloce directory, canonical when it exists.
    private: PathBuf,
    rules: Vec<Rule>,
    max_scanned: usize,
    budget: Duration,
}

impl Walk {
    /// `None` if the root cannot be read.
    pub fn new(root: &Path, private: &Path) -> Option<Self> {
        let root = std::fs::canonicalize(root).ok()?;
        let private = std::fs::canonicalize(private).unwrap_or_else(|_| private.to_path_buf());
        Some(Self {
            rules: rules(&root),
            root,
            private,
            max_scanned: MAX_SCANNED,
            budget: BUDGET,
        })
    }

    /// Up to [`MAX_RESULTS`] paths relative to the root; a folder ends with `/`.
    pub fn complete(&self, query: &str) -> Vec<Completion> {
        if query.starts_with('/') || query.contains('\\') {
            return Vec::new();
        }
        let found = match query.rsplit_once('/') {
            Some((dir, leaf)) => self.inside(dir, leaf),
            None if query.is_empty() => self.inside("", ""),
            None => self.search(query),
        };
        found.unwrap_or_default()
    }

    /// Hidden, secret, or the Veloce directory; `rel` is under the root.
    fn refused(&self, rel: &Path) -> bool {
        let hidden = rel
            .components()
            .any(|c| c.as_os_str().as_encoded_bytes().starts_with(b"."));
        hidden || is_secret(rel) || self.root.join(rel).starts_with(&self.private)
    }

    /// Left out of suggestions by default.
    fn skipped(&self, rel: &Path, dir: bool) -> bool {
        let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let whole = rel.to_string_lossy();
        (dir && NOISY.contains(&name))
            || self.rules.iter().any(|rule| {
                (dir || !rule.dirs_only)
                    && glob(&rule.pattern, if rule.anchored { &whole } else { name })
            })
    }

    /// What is behind an entry: `(is a folder, is a link)`. A link must lead
    /// to somewhere that may be shown, under the root.
    fn kind(&self, path: &Path) -> Option<(bool, bool)> {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_symlink() {
            return (meta.is_dir() || meta.is_file()).then_some((meta.is_dir(), false));
        }
        let real = std::fs::canonicalize(path).ok()?;
        let rel = real.strip_prefix(&self.root).ok()?;
        let real_meta = real.metadata().ok()?;
        let shown = !self.refused(rel) && (real_meta.is_dir() || real_meta.is_file());
        shown.then_some((real_meta.is_dir(), true))
    }

    fn done(mut path: String, dir: bool) -> Completion {
        if dir {
            path.push('/');
        }
        Completion { path, dir }
    }

    /// `rel` written with `/`.
    fn slashed(rel: &Path) -> String {
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The content of folder `dir` whose names start with `leaf`.
    fn inside(&self, typed: &str, leaf: &str) -> Option<Vec<Completion>> {
        let base = if typed.is_empty() {
            self.root.clone()
        } else {
            resolve(&self.root, typed).ok()?
        };
        // After links: out of the root is the same as absent.
        let rel = base.strip_prefix(&self.root).ok()?.to_path_buf();
        if !base.is_dir() || self.refused(&rel) {
            return None;
        }
        // A path that went into `target/` or the like asks for what is there.
        let mut walked = PathBuf::new();
        let explicit = rel.components().any(|c| {
            walked.push(c);
            self.skipped(&walked, true)
        });
        let leaf = leaf.to_lowercase();
        let start = Instant::now();
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&base).ok()?.take(self.max_scanned) {
            if start.elapsed() > self.budget {
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || !name.to_lowercase().starts_with(&leaf) {
                continue;
            }
            let Some((dir, _)) = self.kind(&entry.path()) else {
                continue;
            };
            let real = rel.join(&name);
            if self.refused(&real) || (!explicit && self.skipped(&real, dir)) {
                continue;
            }
            // Written as typed: a link in the path stays the one chosen.
            let shown = if typed.is_empty() {
                name.clone()
            } else {
                format!("{typed}/{name}")
            };
            found.push((!dir, name.to_lowercase(), shown, dir));
        }
        found.sort();
        found.truncate(MAX_RESULTS);
        Some(
            found
                .into_iter()
                .map(|(_, _, path, dir)| Self::done(path, dir))
                .collect(),
        )
    }

    /// Names that look like `query` anywhere in the tree, breadth first.
    fn search(&self, query: &str) -> Option<Vec<Completion>> {
        let query = query.to_lowercase();
        let start = Instant::now();
        let mut scanned = 0;
        let mut found = Vec::new();
        let mut level = vec![PathBuf::new()];
        'levels: for _ in 0..MAX_DEPTH {
            let mut next = Vec::new();
            for rel in level {
                let Ok(entries) = std::fs::read_dir(self.root.join(&rel)) else {
                    continue;
                };
                for entry in entries {
                    scanned += 1;
                    if scanned > self.max_scanned || start.elapsed() > self.budget {
                        break 'levels;
                    }
                    let Ok(entry) = entry else { continue };
                    let Ok(name) = entry.file_name().into_string() else {
                        continue;
                    };
                    if name.starts_with('.') {
                        continue;
                    }
                    let Some((dir, linked)) = self.kind(&entry.path()) else {
                        continue;
                    };
                    let path = rel.join(&name);
                    if self.refused(&path) || self.skipped(&path, dir) {
                        continue;
                    }
                    if let Some(rank) = rank(&name.to_lowercase(), &query) {
                        let shown = Self::slashed(&path);
                        found.push((rank, path.components().count(), shown, dir));
                    }
                    // A link is shown, never walked into.
                    if dir && !linked {
                        next.push(path);
                    }
                }
            }
            level = next;
        }
        found.sort();
        found.truncate(MAX_RESULTS);
        Some(
            found
                .into_iter()
                .map(|(_, _, path, dir)| Self::done(path, dir))
                .collect(),
        )
    }
}

/// How well `name` matches `query`, 0 being the best; both lowercase.
fn rank(name: &str, query: &str) -> Option<u8> {
    if name.starts_with(query) {
        return Some(0);
    }
    if name.contains(query) {
        return Some(1);
    }
    let mut left = name.chars();
    query.chars().all(|q| left.any(|c| c == q)).then_some(2)
}

fn rules(root: &Path) -> Vec<Rule> {
    let path = root.join(".gitignore");
    // A link could name any file of the machine.
    if path.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .take(MAX_RULES)
        .filter_map(|line| {
            let dirs_only = line.ends_with('/');
            let pattern = line.trim_end_matches('/');
            let anchored = pattern.contains('/');
            let pattern = pattern.trim_start_matches('/');
            (!pattern.is_empty()).then(|| Rule {
                pattern: pattern.to_owned(),
                anchored,
                dirs_only,
            })
        })
        .collect()
}

/// `*` (anything but `/`) and `?`; the rest is literal. Linear in the
/// product of the lengths: a rule cannot make the walk slow.
fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    // `row[j]`: the first `j` characters of `p` match what was read of `text`.
    let mut row: Vec<bool> = vec![true];
    for j in 1..=p.len() {
        row.push(row[j - 1] && p[j - 1] == '*');
    }
    for c in text.chars() {
        let mut next = vec![false];
        for j in 1..=p.len() {
            let step = match p[j - 1] {
                '*' => next[j - 1] || (row[j] && c != '/'),
                '?' => row[j - 1] && c != '/',
                x => row[j - 1] && x == c,
            };
            next.push(step);
        }
        row = next;
    }
    row[p.len()]
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(test: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("veloce-complete-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root.canonicalize().unwrap())
        }

        fn file(&self, path: &str) -> &Self {
            let full = self.0.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "x").unwrap();
            self
        }

        /// Without the time budget: on a loaded machine 200 ms may pass before
        /// the walk ends, and the results would depend on the clock. The test of
        /// the budget sets it itself.
        fn walk(&self) -> Walk {
            let mut walk = Walk::new(&self.0.join("project"), &self.0.join("veloce")).unwrap();
            walk.budget = Duration::from_secs(3600);
            walk
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn paths(found: Vec<Completion>) -> Vec<String> {
        found.into_iter().map(|c| c.path).collect()
    }

    #[test]
    fn globs_are_simple() {
        for (pattern, text, yes) in [
            ("*.log", "a.log", true),
            ("*.log", "a.logs", false),
            ("a?c", "abc", true),
            ("a*c", "abbbc", true),
            ("a*c", "a/c", false),
            ("build", "build", true),
            ("build", "rebuild", false),
            ("docs/*.md", "docs/a.md", true),
            ("*", "", true),
            ("a*", "", false),
        ] {
            assert_eq!(glob(pattern, text), yes, "{pattern} {text}");
        }
    }

    #[test]
    fn a_path_cannot_leave_the_root() {
        let t = Tree::new("escape");
        t.file("project/src/main.rs")
            .file("outside/stolen.txt")
            .file("project/src/lib.rs");
        symlink(t.0.join("outside"), t.0.join("project/door")).unwrap();
        symlink(t.0.join("outside/stolen.txt"), t.0.join("project/loot.txt")).unwrap();
        symlink(t.0.join("project/src"), t.0.join("project/shortcut")).unwrap();
        let walk = t.walk();
        for query in [
            "../",
            "../outside/",
            "src/../../",
            "src/../../outside/s",
            "door/",
            "door/st",
            "/",
            "/etc/",
            "..",
        ] {
            let found = paths(walk.complete(query));
            assert!(found.is_empty(), "{query}: {found:?}");
        }
        // Neither listed nor found by name: the link leaves the root.
        let top = paths(walk.complete(""));
        assert_eq!(top, ["shortcut/", "src/"]);
        assert!(paths(walk.complete("stolen")).is_empty());
        assert!(paths(walk.complete("loot")).is_empty());
        // A link that stays inside is fine, and is not walked into when searching.
        assert_eq!(
            paths(walk.complete("shortcut/")),
            ["shortcut/lib.rs", "shortcut/main.rs"]
        );
        assert_eq!(paths(walk.complete("main")), ["src/main.rs"]);
        // Missing and refused look the same.
        assert_eq!(walk.complete("nothing/"), walk.complete("door/"));
    }

    #[test]
    fn secrets_hidden_folders_and_the_veloce_directory_are_never_given() {
        let t = Tree::new("secret");
        t.file("project/.env")
            .file("project/.env.local")
            .file("project/.git/config")
            .file("project/.hidden/note.md")
            .file("project/key.pem")
            .file("project/id_rsa")
            .file("project/credentials.json")
            .file("project/src/.env")
            .file("project/src/ok.rs")
            .file("project/veloce/bots/a.toml");
        let mut walk = Walk::new(&t.0.join("project"), &t.0.join("project/veloce")).unwrap();
        walk.budget = Duration::from_secs(3600);
        assert_eq!(paths(walk.complete("")), ["src/"]);
        for query in [
            ".e",
            ".env",
            ".git/",
            ".git/co",
            ".hidden/",
            "src/.",
            "src/.env",
            "key",
            "id_rsa",
            "cred",
            "veloce/",
            "veloce/bots/",
            "config",
            "note",
            "a.toml",
        ] {
            let found = paths(walk.complete(query));
            assert!(found.is_empty(), "{query}: {found:?}");
        }
        assert_eq!(paths(walk.complete("src/")), ["src/ok.rs"]);
        // A link to a secret is not shown either.
        symlink(t.0.join("project/.env"), t.0.join("project/innocent.txt")).unwrap();
        symlink(t.0.join("project/.git"), t.0.join("project/history")).unwrap();
        assert!(paths(walk.complete("innocent")).is_empty());
        assert!(paths(walk.complete("history/")).is_empty());
        assert_eq!(paths(walk.complete("")), ["src/"]);
    }

    #[test]
    fn heavy_folders_are_left_out_unless_the_prefix_enters_them() {
        let t = Tree::new("noisy");
        t.file("project/src/main.rs")
            .file("project/target/debug/app")
            .file("project/target/notes.txt")
            .file("project/node_modules/react/index.js")
            .file("project/dist/bundle.js")
            .file("project/src/dist/inner.js");
        let walk = t.walk();
        assert_eq!(paths(walk.complete("")), ["src/"]);
        assert_eq!(paths(walk.complete("src/")), ["src/main.rs"]);
        assert_eq!(paths(walk.complete("t")), Vec::<String>::new());
        assert!(paths(walk.complete("bundle")).is_empty());
        assert!(paths(walk.complete("react")).is_empty());
        assert!(paths(walk.complete("app")).is_empty());
        assert_eq!(paths(walk.complete("tar")), Vec::<String>::new());
        // Written by the human: the list follows.
        assert_eq!(
            paths(walk.complete("target/")),
            ["target/debug/", "target/notes.txt"]
        );
        assert_eq!(paths(walk.complete("target/de")), ["target/debug/"]);
        assert_eq!(paths(walk.complete("target/debug/")), ["target/debug/app"]);
        assert_eq!(
            paths(walk.complete("node_modules/re")),
            ["node_modules/react/"]
        );
        assert_eq!(paths(walk.complete("src/dist/")), ["src/dist/inner.js"]);
        assert_eq!(paths(walk.complete("dist/b")), ["dist/bundle.js"]);
        // Secrets stay out even there.
        t.file("project/target/.env")
            .file("project/target/id_ed25519");
        assert_eq!(
            paths(walk.complete("target/")),
            ["target/debug/", "target/notes.txt"]
        );
    }

    #[test]
    fn the_gitignore_of_the_root_is_followed() {
        let t = Tree::new("gitignore");
        t.file("project/.gitignore")
            .file("project/src/main.rs")
            .file("project/src/gen.tmp")
            .file("project/out/result.txt")
            .file("project/build.log")
            .file("project/docs/api.md")
            .file("project/docs/draft.md")
            .file("project/keep.txt");
        std::fs::write(
            t.0.join("project/.gitignore"),
            "# comment\n\n*.log\n*.tmp\n/out/\ndocs/draft.md\n!keep.txt\n",
        )
        .unwrap();
        let walk = t.walk();
        assert_eq!(paths(walk.complete("")), ["docs/", "src/", "keep.txt"]);
        assert_eq!(paths(walk.complete("src/")), ["src/main.rs"]);
        assert_eq!(paths(walk.complete("docs/")), ["docs/api.md"]);
        assert!(paths(walk.complete("result")).is_empty());
        assert!(paths(walk.complete("gen")).is_empty());
        assert_eq!(paths(walk.complete("draft")), Vec::<String>::new());
        // Typed in full, an ignored folder is listed.
        assert_eq!(paths(walk.complete("out/")), ["out/result.txt"]);
        // A link in place of the file reads nothing.
        std::fs::remove_file(t.0.join("project/.gitignore")).unwrap();
        symlink(
            t.0.join("project/src/gen.tmp"),
            t.0.join("project/.gitignore"),
        )
        .unwrap();
        assert!(t.walk().rules.is_empty());
    }

    #[test]
    fn the_search_is_bounded() {
        let t = Tree::new("bounded");
        for i in 0..30 {
            t.file(&format!("project/a/file{i:02}.txt"));
        }
        for i in 0..80 {
            t.file(&format!("project/many/item{i:02}.txt"));
        }
        let mut walk = t.walk();
        // Most to least relevant: prefix, then inside the name; folders first when listing.
        assert_eq!(paths(walk.complete("file0"))[0], "a/file00.txt");
        assert_eq!(walk.complete("item").len(), MAX_RESULTS);
        assert_eq!(walk.complete("many/").len(), MAX_RESULTS);
        // Fewer entries read than there are files.
        walk.max_scanned = 20;
        assert!(walk.complete("txt").len() <= 20);
        walk.max_scanned = MAX_SCANNED;
        // Depth: the ninth level is not reached.
        let deep = "d1/d2/d3/d4/d5/d6/d7/d8/d9";
        t.file(&format!("project/{deep}/needle.txt"));
        t.file("project/d1/d2/d3/d4/d5/d6/d7/found.txt");
        assert_eq!(
            paths(walk.complete("found")),
            ["d1/d2/d3/d4/d5/d6/d7/found.txt"]
        );
        assert!(paths(walk.complete("needle")).is_empty());
        // Typing the path still gets there.
        assert_eq!(
            paths(walk.complete(&format!("{deep}/"))),
            [format!("{deep}/needle.txt")]
        );
        // Time.
        walk.budget = Duration::ZERO;
        assert!(walk.complete("txt").is_empty());
    }

    #[test]
    fn the_name_search_ranks_and_marks_folders() {
        let t = Tree::new("rank");
        t.file("project/src/hub.rs")
            .file("project/crates/core/src/hub_tests.rs")
            .file("project/docs/github.md")
            .file("project/hub/mod.rs");
        let walk = t.walk();
        assert_eq!(
            walk.complete("hub"),
            [
                Completion {
                    path: "hub/".into(),
                    dir: true
                },
                Completion {
                    path: "src/hub.rs".into(),
                    dir: false
                },
                Completion {
                    path: "crates/core/src/hub_tests.rs".into(),
                    dir: false
                },
                Completion {
                    path: "docs/github.md".into(),
                    dir: false
                },
            ]
        );
        assert_eq!(paths(walk.complete("HuB")).len(), 4);
        assert_eq!(paths(walk.complete("hs"))[0], "src/hub.rs");
    }
}
