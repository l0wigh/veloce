//! Auto mode: each tool call is allowed, submitted for approval or denied.

mod checkpoint;
mod paths;
pub mod sandbox;

pub use checkpoint::{Checkpoints, Undone, turn_id};
pub use paths::{is_secret, resolve};

use std::path::{Path, PathBuf};

use globset::{Glob, GlobMatcher};
use serde::Deserialize;
use veloce_proto::Profile;

/// What a tool call wants to do. Paths are already resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    Read(PathBuf),
    Write(PathBuf),
    Shell(String),
    Network(String),
    /// Talk to another bot.
    Talk(String),
    /// Create, modify or remove a bot.
    Manage(String),
    /// Write a memory; the `global` scope affects every project.
    Remember(String),
    /// Write a skill, which will guide the following turns.
    Learn(String),
}

/// Rights of a shell command in the sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Read-only workspace, no network.
    ReadOnly,
    /// Writable workspace, no network.
    Write,
    /// Writable workspace and network.
    Full,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Allow(Mode),
    Ask(String),
    Deny(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    tool: String,
    /// Glob pattern on the command, the URL or the workspace-relative path.
    pattern: String,
    action: Action,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    rules: Vec<RawRule>,
}

#[derive(Debug, Clone)]
struct Rule {
    tool: String,
    matcher: GlobMatcher,
    action: Action,
}

#[derive(Debug, Clone)]
pub struct Policy {
    profile: Profile,
    workspace: PathBuf,
    /// Veloce directory: never accessible to tools.
    private: PathBuf,
    rules: Vec<Rule>,
    sandboxed: bool,
}

/// Characters that allow chaining, redirecting or substituting commands.
const SHELL_META: &[char] = &[
    ';', '&', '|', '<', '>', '`', '$', '(', ')', '{', '}', '\n', '\r', '\\',
];

/// Commands run without asking, read-only in the sandbox.
const READ_ONLY: &[&str] = &[
    "ls",
    "pwd",
    "cat",
    "head",
    "tail",
    "wc",
    "stat",
    "grep",
    "rg",
    "git status",
    "git log",
    "git diff",
];

fn is_read_only(command: &str, workspace: &Path) -> bool {
    !command.contains(SHELL_META)
        && READ_ONLY.iter().any(|allowed| {
            command
                .strip_prefix(allowed)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        && !command.split_whitespace().any(|a| {
            // An absolute path is only accepted inside the project.
            (a.starts_with('/') && !Path::new(a).starts_with(workspace))
                || a.starts_with('~')
                || a.contains("..")
                || is_secret(Path::new(a))
        })
}

fn is_config(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str() == ".git" || c.as_os_str() == ".veloce")
}

impl Policy {
    /// `workspace` must be canonical.
    pub fn new(profile: Profile, workspace: PathBuf, private: PathBuf) -> Self {
        let private = private.canonicalize().unwrap_or(private);
        Self {
            profile,
            workspace,
            private,
            rules: Vec::new(),
            sandboxed: sandbox::available(),
        }
    }

    /// Adds the rules of a `policy.toml`. A file that is not `trusted` (project)
    /// can only restrict: its `allow` rules are ignored.
    pub fn add_rules(&mut self, text: &str, trusted: bool) -> Result<(), String> {
        let file: RuleFile = toml::from_str(text).map_err(|e| e.to_string())?;
        for rule in file.rules {
            if rule.action == Action::Allow && !trusted {
                continue;
            }
            let matcher = Glob::new(&rule.pattern)
                .map_err(|e| e.to_string())?
                .compile_matcher();
            self.rules.push(Rule {
                tool: rule.tool,
                matcher,
                action: rule.action,
            });
        }
        Ok(())
    }

    fn matches(&self, tool: &str, subject: &str, action: Action) -> bool {
        self.rules
            .iter()
            .any(|r| r.action == action && r.tool == tool && r.matcher.is_match(subject))
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Requests that no judge settles: an `ask` rule of the user, or a write
    /// into the git or Veloce configuration.
    pub fn needs_human(&self, tool: &str, access: &Access) -> bool {
        self.matches(tool, &self.subject(access), Action::Ask)
            || matches!(access, Access::Write(p) if is_config(p))
    }

    /// What the rule patterns are matched against.
    fn subject(&self, access: &Access) -> String {
        match access {
            Access::Read(p) | Access::Write(p) => p
                .strip_prefix(&self.workspace)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned(),
            Access::Shell(s)
            | Access::Network(s)
            | Access::Talk(s)
            | Access::Manage(s)
            | Access::Remember(s)
            | Access::Learn(s) => s.clone(),
        }
    }

    pub fn evaluate(&self, tool: &str, access: &Access) -> Decision {
        let subject = self.subject(access);
        // Denials first: no profile or rule lifts them.
        if let Access::Read(p) | Access::Write(p) = access {
            if p.starts_with(&self.private) {
                return Decision::Deny("private Veloce directory".into());
            }
            if is_secret(p) {
                return Decision::Deny("file likely to contain a secret".into());
            }
        }
        if self.matches(tool, &subject, Action::Deny) {
            return Decision::Deny("`deny` rule".into());
        }
        if self.matches(tool, &subject, Action::Ask) {
            return Decision::Ask("`ask` rule".into());
        }
        // An `allow` rule does not cover a compound command.
        let simple = !matches!(access, Access::Shell(c) if c.contains(SHELL_META));
        if simple && self.matches(tool, &subject, Action::Allow) {
            return Decision::Allow(Mode::Write);
        }
        if self.profile == Profile::Yolo {
            return Decision::Allow(Mode::Full);
        }

        let inside = |p: &Path| p.starts_with(&self.workspace);
        // In `$HOME` or `/`, "inside the workspace" no longer protects anything.
        let broad = std::env::var_os("HOME")
            .is_some_and(|home| Path::new(&home).starts_with(&self.workspace));
        match access {
            Access::Read(p) if inside(p) && !broad => Decision::Allow(Mode::ReadOnly),
            Access::Read(_) => Decision::Ask("read outside the project".into()),
            Access::Write(p) if !inside(p) || broad => {
                Decision::Ask("write outside the project".into())
            }
            Access::Write(p) if is_config(p) => {
                Decision::Ask("write into the git or Veloce configuration".into())
            }
            Access::Write(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Write(_) => Decision::Ask("strict profile".into()),
            Access::Shell(c)
                if self.profile >= Profile::Auto
                    && self.sandboxed
                    && !broad
                    && is_read_only(c, &self.workspace) =>
            {
                Decision::Allow(Mode::ReadOnly)
            }
            Access::Shell(_) if self.sandboxed => Decision::Ask("shell command".into()),
            Access::Shell(_) => Decision::Ask("shell command WITHOUT sandbox".into()),
            Access::Network(_) => Decision::Ask("network access".into()),
            Access::Talk(_) => Decision::Allow(Mode::ReadOnly),
            Access::Manage(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Manage(_) => Decision::Ask("strict profile".into()),
            Access::Remember(scope) if self.profile >= Profile::Auto && scope != "global" => {
                Decision::Allow(Mode::Write)
            }
            Access::Remember(_) => Decision::Ask("long-term memory".into()),
            Access::Learn(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Learn(_) => Decision::Ask("strict profile".into()),
        }
    }
}
