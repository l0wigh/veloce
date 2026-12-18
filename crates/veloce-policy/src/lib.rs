//! Auto mode: each tool call is allowed, submitted for approval or denied.

mod checkpoint;
pub mod exec;
mod paths;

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
    /// A shell command that goes on after the turn. Rules of `keep` allow it,
    /// never those of `shell`, whose `deny` and `ask` still apply.
    Keep(String),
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

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Allow,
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
    /// A folder outside the workspace that is read without asking.
    readable: Option<PathBuf>,
}

/// Characters that allow chaining, redirecting or substituting commands.
const SHELL_META: &[char] = &[
    ';', '&', '|', '<', '>', '`', '$', '(', ')', '{', '}', '\n', '\r', '\\',
];

/// Quotes and wildcards: the shell would read other paths than the ones checked.
const EXPANSION: &[char] = &['\'', '"', '*', '?', '['];

/// Commands run without asking. These are heuristics against accidents, not a
/// barrier: nothing isolates the command once it runs.
const READ_ONLY: &[&str] = &[
    "ls",
    "pwd",
    "cat",
    "head",
    "tail",
    "wc",
    "stat",
    "grep",
    "git status",
    "git log",
    "git diff",
];

/// Name of the rules about processes that outlive the turn.
const KEEP: &str = "keep";

/// Long options that write a file, run a program or read paths not on the line.
const RISKY: &[&str] = &[
    "--output",
    "--ext-diff",
    "--textconv",
    "--files0-from",
    "--recursive",
    "--dereference-recursive",
    "--directories",
];

fn is_risky_option(command: &str, option: &str) -> bool {
    // A value glued to the option would escape the path check.
    if option.contains(['=', '/', '.']) {
        return true;
    }
    if option.starts_with("--") {
        // Abbreviations are accepted by these programs.
        return option.len() > 2 && RISKY.iter().any(|r| r.starts_with(option));
    }
    // `grep`: recursion reads secrets too, `-f` takes a file.
    command == "grep" && option.contains(['r', 'R', 'd', 'f'])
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
            readable: None,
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

    /// Lets `folder` be read without asking; denials and `ask` rules still
    /// apply. It may not exist yet.
    pub fn allow_read(&mut self, folder: &Path) {
        // Only what is above it is resolved: a link in its place grants nothing.
        let parent = folder.ancestors().skip(1).find_map(|above| {
            let real = above.canonicalize().ok()?;
            Some(real.join(folder.strip_prefix(above).ok()?))
        });
        self.readable = parent;
    }

    fn is_readable(&self, path: &Path) -> bool {
        self.readable.as_ref().is_some_and(|r| path.starts_with(r))
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Requests that no judge settles: an `ask` rule of the user, or a write
    /// into the git or Veloce configuration.
    pub fn needs_human(&self, tool: &str, access: &Access) -> bool {
        let subject = self.subject(access);
        self.matches(tool, &subject, Action::Ask)
            || matches!(access, Access::Keep(_)) && self.matches(KEEP, &subject, Action::Ask)
            || matches!(access, Access::Write(p) if is_config(p))
    }

    /// Whether a shell command is one of those that only read (see
    /// `is_read_only`), whatever the profile.
    pub fn reads_only(&self, line: &str) -> bool {
        self.is_read_only(line)
    }

    /// A command that only reads files of the workspace that tools may read.
    fn is_read_only(&self, line: &str) -> bool {
        if line.contains(SHELL_META) || line.contains(EXPANSION) {
            return false;
        }
        let Some((command, rest)) = READ_ONLY.iter().find_map(|allowed| {
            let rest = line.strip_prefix(allowed)?;
            (rest.is_empty() || rest.starts_with(' ')).then_some((*allowed, rest))
        }) else {
            return false;
        };
        rest.split_whitespace().all(|a| {
            if a.starts_with('-') {
                return !is_risky_option(command, a);
            }
            !a.starts_with('~')
                && resolve(&self.workspace, a).is_ok_and(|p| {
                    (p.starts_with(&self.workspace) || self.is_readable(&p))
                        && !p.starts_with(&self.private)
                        && !is_secret(&p)
                })
        })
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
            | Access::Keep(s)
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
        // The names whose `deny` and `ask` rules apply, and whose `allow` ones do.
        let (guarded, granting) = match access {
            Access::Keep(_) => ([tool, KEEP], KEEP),
            _ => ([tool, tool], tool),
        };
        let ruled = |action| guarded.iter().any(|t| self.matches(t, &subject, action));
        if ruled(Action::Deny) {
            return Decision::Deny("`deny` rule".into());
        }
        if ruled(Action::Ask) {
            return Decision::Ask("`ask` rule".into());
        }
        // An `allow` rule does not cover a compound command.
        let simple = !matches!(access, Access::Shell(c) | Access::Keep(c)
            if c.contains(SHELL_META));
        if simple && self.matches(granting, &subject, Action::Allow) {
            return Decision::Allow;
        }
        if self.profile == Profile::Yolo {
            return Decision::Allow;
        }

        let inside = |p: &Path| p.starts_with(&self.workspace);
        // In `$HOME` or `/`, "inside the workspace" no longer protects anything.
        let broad = std::env::var_os("HOME")
            .is_some_and(|home| Path::new(&home).starts_with(&self.workspace));
        match access {
            Access::Read(p) if inside(p) && !broad => Decision::Allow,
            Access::Read(p) if self.is_readable(p) => Decision::Allow,
            Access::Read(_) => Decision::Ask("read outside the project".into()),
            Access::Write(p) if !inside(p) || broad => {
                Decision::Ask("write outside the project".into())
            }
            Access::Write(p) if is_config(p) => {
                Decision::Ask("write into the git or Veloce configuration".into())
            }
            Access::Write(_) if self.profile >= Profile::Auto => Decision::Allow,
            Access::Write(_) => Decision::Ask("strict profile".into()),
            Access::Shell(c) if self.profile >= Profile::Auto && !broad && self.is_read_only(c) => {
                Decision::Allow
            }
            Access::Shell(_) => Decision::Ask("shell command".into()),
            Access::Keep(_) => {
                Decision::Ask("`keep`: the process goes on running after this turn".into())
            }
            Access::Network(_) => Decision::Ask("network access".into()),
            Access::Talk(_) => Decision::Allow,
            Access::Manage(_) if self.profile >= Profile::Auto => Decision::Allow,
            Access::Manage(_) => Decision::Ask("strict profile".into()),
            Access::Remember(scope) if self.profile >= Profile::Auto && scope != "global" => {
                Decision::Allow
            }
            Access::Remember(_) => Decision::Ask("long-term memory".into()),
            Access::Learn(_) if self.profile >= Profile::Auto => Decision::Allow,
            Access::Learn(_) => Decision::Ask("strict profile".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(profile: Profile, rules: &str) -> Policy {
        let workspace = PathBuf::from("/nowhere/project");
        let mut policy = Policy::new(profile, workspace, PathBuf::from("/nowhere/private"));
        policy.add_rules(rules, true).unwrap();
        policy
    }

    fn rule(tool: &str, action: &str) -> String {
        format!("[[rules]]\ntool='{tool}'\npattern='*'\naction='{action}'\n")
    }

    #[test]
    fn keep_is_allowed_apart_from_shell_and_still_bound_by_it() {
        let keep = Access::Keep("tail -f log".into());
        let ruled = |profile, rules: &str| policy(profile, rules).evaluate("shell", &keep);
        // Read-only commands run without asking, not once kept.
        let auto = policy(Profile::Auto, "");
        let plain = Access::Shell("tail -f log".into());
        assert_eq!(auto.evaluate("shell", &plain), Decision::Allow);
        assert!(matches!(ruled(Profile::Auto, ""), Decision::Ask(_)));
        assert!(matches!(ruled(Profile::Smart, ""), Decision::Ask(_)));
        assert_eq!(ruled(Profile::Yolo, ""), Decision::Allow);
        let allow_shell = rule("shell", "allow");
        assert!(matches!(
            ruled(Profile::Auto, &allow_shell),
            Decision::Ask(_)
        ));
        assert_eq!(
            ruled(Profile::Auto, &rule("keep", "allow")),
            Decision::Allow
        );
        for tool in ["shell", "keep"] {
            let deny = rule(tool, "deny") + &rule("keep", "allow");
            assert!(matches!(ruled(Profile::Yolo, &deny), Decision::Deny(_)));
            let ask = policy(Profile::Yolo, &(rule(tool, "ask") + &rule("keep", "allow")));
            assert!(matches!(ask.evaluate("shell", &keep), Decision::Ask(_)));
            assert!(ask.needs_human("shell", &keep));
        }
        // A rule of `keep` does not cover a compound command, nor `shell`.
        let chained = Access::Keep("serve; rm x".into());
        let policy = policy(Profile::Strict, &rule("keep", "allow"));
        assert!(matches!(
            policy.evaluate("shell", &chained),
            Decision::Ask(_)
        ));
        assert!(matches!(policy.evaluate("shell", &plain), Decision::Ask(_)));
    }

    #[test]
    fn plan_mode_lets_only_the_reading_commands_through() {
        let policy = policy(Profile::Yolo, "");
        for line in [
            "ls",
            "pwd",
            "cat notes.txt",
            "git status",
            "git log",
            "grep todo a.rs",
        ] {
            assert!(policy.reads_only(line), "{line}");
        }
        for line in [
            "ls > f",
            "cat x | sh",
            "cat x >> y",
            "ls; rm x",
            "ls && touch x",
            "cat $(rm x)",
            "echo hi",
            "touch x",
            "cargo test",
            "git commit -m x",
            "git diff --output=x",
            "grep -r todo .",
            "cat ~/.ssh/id_rsa",
            "cat /etc/passwd",
        ] {
            assert!(!policy.reads_only(line), "{line}");
        }
    }
}
