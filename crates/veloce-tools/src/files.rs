use std::path::{Path, PathBuf};

use futures::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use veloce_policy::{Access, is_secret, resolve};
use veloce_proto::ToolDef;

use crate::{Call, Context, Tool, arg, def};

const MAX_FILE: u64 = 2_000_000;
const MAX_MATCHES: usize = 200;

fn target(args: &Value, context: &Context) -> Result<PathBuf, String> {
    resolve(&context.workspace, args["path"].as_str().unwrap_or("."))
}

fn read_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{} : {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(format!("{} : pas un fichier, ou trop gros", path.display()));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))
}

/// Fichiers sous `root`, sans suivre les liens ni entrer dans les secrets.
fn walk(root: PathBuf, private: PathBuf) -> impl Iterator<Item = PathBuf> {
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
        .take(50_000)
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
            let text = read_text(&path)?;
            let count = if old.is_empty() {
                0
            } else {
                text.matches(old).count()
            };
            if count != 1 {
                return Err(format!("`old` found {count} times, expected exactly 1"));
            }
            context
                .checkpoints
                .write(&call.turn, &path, text.replacen(old, new, 1).as_bytes())
                .map_err(|e| e.to_string())?;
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
        async move {
            let root = target(&call.args, &context)?;
            let matcher = globset::GlobBuilder::new(arg(&call.args, "pattern")?)
                .literal_separator(true)
                .build()
                .map_err(|e| e.to_string())?
                .compile_matcher();
            let found: Vec<String> = walk(root.clone(), context.private)
                .filter_map(|p| {
                    let relative = p.strip_prefix(&root).ok()?;
                    matcher
                        .is_match(relative)
                        .then(|| relative.display().to_string())
                })
                .take(MAX_MATCHES)
                .collect();
            Ok(if found.is_empty() {
                "no match".into()
            } else {
                found.join("\n")
            })
        }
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
        async move {
            let root = target(&call.args, &context)?;
            let regex =
                regex::Regex::new(arg(&call.args, "pattern")?).map_err(|e| e.to_string())?;
            let mut found = Vec::new();
            for path in walk(root.clone(), context.private) {
                let Ok(text) = read_text(&path) else { continue };
                let name = path.strip_prefix(&context.workspace).unwrap_or(&path);
                for (i, line) in text.lines().enumerate() {
                    if regex.is_match(line) {
                        let line: String = line.chars().take(200).collect();
                        found.push(format!("{}:{}: {line}", name.display(), i + 1));
                        if found.len() == MAX_MATCHES {
                            return Ok(found.join("\n"));
                        }
                    }
                }
            }
            Ok(if found.is_empty() {
                "no match".into()
            } else {
                found.join("\n")
            })
        }
        .boxed()
    }
}
