use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_policy::{Access, is_secret, resolve};
use veloce_proto::ToolDef;

use crate::{Call, Context, Tool, arg, def};

const MAX_FILE: u64 = 2_000_000;
const MAX_MATCHES: usize = 200;
/// Files and folders a search goes through before it gives up.
const MAX_ENTRIES: usize = if cfg!(test) { 1_000 } else { 50_000 };

fn target(args: &Value, context: &Context) -> Result<PathBuf, String> {
    resolve(&context.workspace, args["path"].as_str().unwrap_or("."))
}

fn read_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(format!("{}: not a file, or too large", path.display()));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs a search apart from the async threads, which it would hold for as long
/// as the folder is large. Given up (the turn is stopped), it is told so.
async fn apart(
    search: impl FnOnce(Arc<AtomicBool>) -> Result<String, String> + Send + 'static,
) -> Result<String, String> {
    struct GivenUp(Arc<AtomicBool>);
    impl Drop for GivenUp {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let given_up = GivenUp(Arc::default());
    let told = given_up.0.clone();
    tokio::task::spawn_blocking(move || search(told))
        .await
        .map_err(|e| e.to_string())?
}

/// What a search found, and why it did not look at everything if it did not: a
/// bot must not take "not looked at" for "not there".
fn report(found: &[String], cut: bool) -> String {
    let mut text = if found.is_empty() {
        "no match".into()
    } else {
        found.join("\n")
    };
    if found.len() == MAX_MATCHES {
        text += &format!(
            "\n[incomplete: stopped at {MAX_MATCHES} matches, there may be more; \
             narrow `pattern` or give a `path`]"
        );
    } else if cut {
        text += &format!(
            "\n[incomplete: stopped after {MAX_ENTRIES} files and folders, the rest was not \
             searched; give a `path` closer to what you look for]"
        );
    }
    text
}

/// Files under `root`, without following links or entering secrets, until
/// `given_up`. `cut` is set if there was more than it goes through.
fn walk(
    root: PathBuf,
    private: PathBuf,
    given_up: Arc<AtomicBool>,
    cut: &Cell<bool>,
) -> impl Iterator<Item = PathBuf> {
    let mut entries = 0;
    walkdir::WalkDir::new(&root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(move |e| {
            e.depth() == 0
                || (!matches!(
                    e.file_name().to_str(),
                    Some("target" | "node_modules" | ".git")
                ) && !is_secret(Path::new(e.file_name()))
                    && !e.path().starts_with(&private))
        })
        .take_while(move |_| !given_up.load(Ordering::Relaxed))
        .take_while(move |_| {
            entries += 1;
            cut.set(entries > MAX_ENTRIES);
            !cut.get()
        })
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
}

pub struct Read;

impl Tool for Read {
    fn def(&self) -> ToolDef {
        def(
            "read",
            "Read a text file.",
            json!({"path": {"type": "string"},
                   "offset": {"type": "integer", "description": "first line, from 1"},
                   "limit": {"type": "integer"}}),
            &["path"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        arg(args, "path")?;
        Ok(Access::Read(target(args, context)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let text = read_text(&target(&call.args, &context)?)?;
            let offset = call.args["offset"].as_u64().unwrap_or(1).max(1) as usize;
            let limit = call.args["limit"]
                .as_u64()
                .map_or(usize::MAX, |n| n as usize);
            Ok(text
                .split_inclusive('\n')
                .skip(offset - 1)
                .take(limit)
                .collect())
        }
        .boxed()
    }
}

pub struct Write;

impl Tool for Write {
    fn def(&self) -> ToolDef {
        def(
            "write",
            "Create or overwrite a file.",
            json!({"path": {"type": "string"}, "content": {"type": "string"}}),
            &["path", "content"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        arg(args, "path")?;
        arg(args, "content")?;
        Ok(Access::Write(target(args, context)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let path = target(&call.args, &context)?;
            let content = arg(&call.args, "content")?;
            context
                .checkpoints
                .write(&call.turn, &path, content.as_bytes())
                .map_err(|e| e.to_string())?;
            Ok(format!("written: {} bytes", content.len()))
        }
        .boxed()
    }
}

pub struct Edit;

impl Tool for Edit {
    fn def(&self) -> ToolDef {
        def(
            "edit",
            "Replace one exact, unique occurrence of `old` with `new` in a file.",
            json!({"path": {"type": "string"}, "old": {"type": "string"}, "new": {"type": "string"}}),
            &["path", "old", "new"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        for name in ["path", "old", "new"] {
            arg(args, name)?;
        }
        Ok(Access::Write(target(args, context)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let path = target(&call.args, &context)?;
            let (old, new) = (arg(&call.args, "old")?, arg(&call.args, "new")?);
            context.checkpoints.change(&call.turn, &path, || {
                let text = read_text(&path)?;
                let count = if old.is_empty() {
                    0
                } else {
                    text.matches(old).count()
                };
                if count != 1 {
                    return Err(format!("`old` found {count} times, expected exactly 1"));
                }
                Ok(text.replacen(old, new, 1))
            })?;
            Ok("edited".into())
        }
        .boxed()
    }
}

pub struct Glob;

impl Tool for Glob {
    fn def(&self) -> ToolDef {
        def(
            "glob",
            "List files matching a glob such as `src/**/*.rs`.",
            json!({"pattern": {"type": "string"}, "path": {"type": "string"}}),
            &["pattern"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        arg(args, "pattern")?;
        Ok(Access::Read(target(args, context)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        apart(move |given_up| {
            let root = target(&call.args, &context)?;
            let matcher = globset::GlobBuilder::new(arg(&call.args, "pattern")?)
                .literal_separator(true)
                .build()
                .map_err(|e| e.to_string())?
                .compile_matcher();
            let cut = Cell::new(false);
            let found: Vec<String> = walk(root.clone(), context.private, given_up, &cut)
                .filter_map(|p| {
                    let relative = p.strip_prefix(&root).ok()?;
                    matcher
                        .is_match(relative)
                        .then(|| relative.display().to_string())
                })
                .take(MAX_MATCHES)
                .collect();
            Ok(report(&found, cut.get()))
        })
        .boxed()
    }
}

pub struct Grep;

impl Tool for Grep {
    fn def(&self) -> ToolDef {
        def(
            "grep",
            "Search file contents with a regex.",
            json!({"pattern": {"type": "string"}, "path": {"type": "string"}}),
            &["pattern"],
        )
    }

    fn access(&self, args: &Value, context: &Context) -> Result<Access, String> {
        arg(args, "pattern")?;
        Ok(Access::Read(target(args, context)?))
    }

    fn run(&self, call: Call, context: Context) -> BoxFuture<'static, Result<String, String>> {
        apart(move |given_up| {
            let root = target(&call.args, &context)?;
            let regex =
                regex::Regex::new(arg(&call.args, "pattern")?).map_err(|e| e.to_string())?;
            let cut = Cell::new(false);
            let mut found = Vec::new();
            for path in walk(root.clone(), context.private, given_up, &cut) {
                let Ok(text) = read_text(&path) else { continue };
                let name = path.strip_prefix(&context.workspace).unwrap_or(&path);
                for (i, line) in text.lines().enumerate() {
                    if regex.is_match(line) {
                        let line: String = line.chars().take(200).collect();
                        found.push(format!("{}:{}: {line}", name.display(), i + 1));
                        if found.len() == MAX_MATCHES {
                            return Ok(report(&found, false));
                        }
                    }
                }
            }
            Ok(report(&found, cut.get()))
        })
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use veloce_policy::Checkpoints;

    use super::*;
    use crate::Limits;

    /// The first poll gives the thread back: the search runs apart, and the
    /// turn that waits for it can still be stopped.
    #[tokio::test]
    async fn a_search_does_not_hold_the_thread() {
        let root = std::env::temp_dir().join(format!("veloce-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..500 {
            std::fs::write(root.join(format!("{i}.txt")), "nothing\n").unwrap();
        }
        std::fs::write(root.join("last.txt"), "needle\n").unwrap();
        let context = Context {
            checkpoints: Checkpoints::new(&root.join("private"), &root),
            private: root.join("private"),
            workspace: root.clone(),
            limits: Limits::default(),
        };
        let call = |pattern: &str| Call {
            args: json!({"pattern": pattern}),
            turn: "t".into(),
        };
        let mut grep = Grep.run(call("needle"), context.clone());
        assert!(futures::poll!(&mut grep).is_pending());
        assert_eq!(grep.await.unwrap(), "last.txt:1: needle");
        let mut glob = Glob.run(call("last.*"), context);
        assert!(futures::poll!(&mut glob).is_pending());
        assert_eq!(glob.await.unwrap(), "last.txt");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two bots at work in a folder: neither edit takes back the other.
    #[test]
    fn edits_of_a_file_at_the_same_time_are_all_kept() {
        const EACH: usize = 40;
        let root = std::env::temp_dir().join(format!("veloce-edits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let lines = |word: &str| -> String {
            let line = |i| format!("{word} {i:03}\n");
            (0..2 * EACH).map(line).collect()
        };
        std::fs::write(root.join("f"), lines("old")).unwrap();
        let context = Context {
            checkpoints: Checkpoints::new(&root.join("private"), &root),
            private: root.join("private"),
            workspace: root.clone(),
            limits: Limits::default(),
        };
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for bot in 0..2 {
                let (context, start) = (&context, &start);
                scope.spawn(move || {
                    start.wait();
                    for i in bot * EACH..(bot + 1) * EACH {
                        let (old, new) = (format!("old {i:03}"), format!("new {i:03}"));
                        let call = Call {
                            args: json!({"path": "f", "old": old, "new": new}),
                            turn: "t".into(),
                        };
                        let edited = Edit.run(call, context.clone());
                        let runtime = tokio::runtime::Builder::new_current_thread().build();
                        runtime.unwrap().block_on(edited).unwrap();
                    }
                });
            }
        });
        let now = std::fs::read_to_string(root.join("f")).unwrap();
        assert_eq!(now, lines("new"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// "no match" must not stand for "not looked at".
    #[tokio::test]
    async fn a_search_says_when_it_is_incomplete() {
        let root = std::env::temp_dir().join(format!("veloce-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("small")).unwrap();
        for i in 0..MAX_ENTRIES {
            std::fs::write(root.join(format!("{i}.txt")), "common\n").unwrap();
        }
        std::fs::write(root.join("small/z.txt"), "needle\n").unwrap();
        let context = Context {
            checkpoints: Checkpoints::new(&root.join("private"), &root),
            private: root.join("private"),
            workspace: root.clone(),
            limits: Limits::default(),
        };
        let run = |tool: &dyn Tool, args: Value| {
            let turn = "t".into();
            tool.run(Call { args, turn }, context.clone())
        };
        let cut = run(&Grep, json!({"pattern": "needle"})).await.unwrap();
        assert!(cut.starts_with("no match\n[incomplete:"), "{cut}");
        let cut = run(&Glob, json!({"pattern": "**/z.txt"})).await.unwrap();
        assert!(cut.starts_with("no match\n[incomplete:"), "{cut}");
        // Enough matches to stop there.
        for (tool, pattern) in [(&Grep as &dyn Tool, "common"), (&Glob, "*.txt")] {
            let full = run(tool, json!({"pattern": pattern})).await.unwrap();
            assert_eq!(full.lines().count(), MAX_MATCHES + 1);
            assert!(full.lines().last().unwrap().starts_with("[incomplete:"));
        }
        // A folder read to its end says nothing more.
        let args = json!({"pattern": "needle", "path": "small"});
        assert_eq!(run(&Grep, args).await.unwrap(), "small/z.txt:1: needle");
        let args = json!({"pattern": "absent", "path": "small"});
        assert_eq!(run(&Grep, args).await.unwrap(), "no match");
        let _ = std::fs::remove_dir_all(&root);
    }
}
