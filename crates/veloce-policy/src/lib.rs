//! Auto mode: each tool call is allowed, submitted for approval or denied.

mod checkpoint;
pub mod exec;
mod paths;

pub use checkpoint::{Checkpoints, Skipped, Undone, turn_id};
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
    /// A tool of an MCP server. `tool` is the name the server gives it; rules
    /// match it as their pattern. The tool is called `mcp__<server>__<tool>`
    /// for the rules, which may also name the whole server, `mcp__<server>`.
    External {
        server: String,
        tool: String,
    },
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
    /// `/tmp`, resolved: a work area treated like the project.
    scratch: Option<PathBuf>,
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
            scratch: Path::new("/tmp").canonicalize().ok(),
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

    fn in_scratch(&self, path: &Path) -> bool {
        self.scratch.as_ref().is_some_and(|s| path.starts_with(s))
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Requests that no judge settles: an `ask` rule of the user, or a write
    /// into the git or Veloce configuration.
    pub fn needs_human(&self, tool: &str, access: &Access) -> bool {
        let subject = self.subject(access);
        self.matches(tool, &subject, Action::Ask)
            || matches!(access, Access::External { server, .. }
                if self.matches(&format!("mcp__{server}"), &subject, Action::Ask))
            || matches!(access, Access::Keep(_)) && self.matches(KEEP, &subject, Action::Ask)
            || matches!(access, Access::Write(p) if is_config(p))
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
                    (p.starts_with(&self.workspace) || self.is_readable(&p) || self.in_scratch(&p))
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
            Access::External { tool, .. } => tool.clone(),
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
        // A tool of an MCP server is also covered by the rules of its server.
        let server = match access {
            Access::External { server, .. } => format!("mcp__{server}"),
            _ => String::new(),
        };
        let (guarded, granting) = match access {
            Access::Keep(_) => ([tool, KEEP], KEEP),
            Access::External { .. } => ([tool, server.as_str()], tool),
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
        let granted = self.matches(granting, &subject, Action::Allow)
            || matches!(access, Access::External { .. })
                && self.matches(&server, &subject, Action::Allow);
        if simple && granted {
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
            Access::Read(p) if self.is_readable(p) || self.in_scratch(p) => Decision::Allow,
            Access::Read(_) => Decision::Ask("read outside the project".into()),
            Access::Write(p) if self.in_scratch(p) && !is_config(p) => {
                if self.profile >= Profile::Auto {
                    Decision::Allow
                } else {
                    Decision::Ask("strict profile".into())
                }
            }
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
            // `auto` is free on the web; `smart` has the judge look at each call
            // (the same `Ask`), and `strict` asks. Not `>= Auto`: `smart` is above.
            Access::Network(_) if self.profile == Profile::Auto => Decision::Allow,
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
            // `smart` asks the judge, which is the agent's part; the others
            // ask the human. A `readOnlyHint` allows nothing.
            Access::External { .. } => Decision::Ask("MCP server tool".into()),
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

    fn scratch_policy(profile: Profile, scratch: &Path) -> Policy {
        let mut policy = policy(profile, "");
        policy.scratch = Some(scratch.to_path_buf());
        policy
    }

    #[test]
    fn tmp_is_a_work_area() {
        let tmp = PathBuf::from("/scratch");
        let auto = scratch_policy(Profile::Auto, &tmp);
        let read = |p: &str| Access::Read(PathBuf::from(p));
        let write = |p: &str| Access::Write(PathBuf::from(p));
        assert_eq!(
            auto.evaluate("read", &read("/scratch/x/a.txt")),
            Decision::Allow
        );
        assert_eq!(
            auto.evaluate("write", &write("/scratch/x/a.txt")),
            Decision::Allow
        );
        assert!(matches!(
            auto.evaluate("read", &read("/elsewhere/a")),
            Decision::Ask(_)
        ));
        assert!(matches!(
            auto.evaluate("write", &write("/elsewhere/a")),
            Decision::Ask(_)
        ));
        let strict = scratch_policy(Profile::Strict, &tmp);
        assert_eq!(
            strict.evaluate("read", &read("/scratch/a")),
            Decision::Allow
        );
        assert!(matches!(
            strict.evaluate("write", &write("/scratch/a")),
            Decision::Ask(_)
        ));
        // Denials stay.
        assert!(matches!(
            auto.evaluate("read", &read("/scratch/x/.env")),
            Decision::Deny(_)
        ));
        assert!(matches!(
            auto.evaluate("write", &write("/scratch/x/.env")),
            Decision::Deny(_)
        ));
        assert!(matches!(
            auto.evaluate("write", &write("/scratch/x/.git/config")),
            Decision::Ask(_)
        ));
        assert!(auto.needs_human("write", &write("/scratch/x/.git/config")));
        // Reading commands.
        assert!(auto.is_read_only("cat /scratch/x"));
        assert!(!auto.is_read_only("cat /scratch/.env"));
        assert!(!auto.is_read_only("cat /elsewhere/x"));
    }

    #[test]
    fn a_link_out_of_tmp_is_not_tmp() {
        let base = std::env::temp_dir().join(format!("veloce-policy-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let scratch = base.join("tmp");
        let outside = base.join("outside");
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, scratch.join("link")).unwrap();
        let scratch = scratch.canonicalize().unwrap();
        let auto = scratch_policy(Profile::Auto, &scratch);
        let real = resolve(&scratch, "link/f").unwrap();
        assert!(!real.starts_with(&scratch));
        assert!(matches!(
            auto.evaluate("write", &Access::Write(real.clone())),
            Decision::Ask(_)
        ));
        assert!(matches!(
            auto.evaluate("read", &Access::Read(real)),
            Decision::Ask(_)
        ));
        let inside = resolve(&scratch, "f").unwrap();
        assert_eq!(
            auto.evaluate("write", &Access::Write(inside)),
            Decision::Allow
        );
        let _ = std::fs::remove_dir_all(&base);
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
    fn only_the_reading_commands_are_read_only() {
        let policy = policy(Profile::Yolo, "");
        for line in [
            "ls",
            "pwd",
            "cat notes.txt",
            "git status",
            "git log",
            "grep todo a.rs",
        ] {
            assert!(policy.is_read_only(line), "{line}");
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
            assert!(!policy.is_read_only(line), "{line}");
        }
    }

    fn mcp(server: &str, tool: &str) -> Access {
        Access::External {
            server: server.into(),
            tool: tool.into(),
        }
    }

    fn rule_on(tool: &str, pattern: &str, action: &str) -> String {
        format!("[[rules]]\ntool='{tool}'\npattern='{pattern}'\naction='{action}'\n")
    }

    const ISSUE: &str = "mcp__github__create_issue";

    #[test]
    fn an_mcp_tool_follows_the_profile() {
        let call = mcp("github", "create_issue");
        assert_eq!(
            policy(Profile::Yolo, "").evaluate(ISSUE, &call),
            Decision::Allow
        );
        for profile in [Profile::Smart, Profile::Auto, Profile::Strict] {
            let decision = policy(profile, "").evaluate(ISSUE, &call);
            assert!(matches!(decision, Decision::Ask(_)), "{profile:?}");
        }
    }

    #[test]
    fn an_mcp_tool_is_asked_whatever_it_claims_to_read() {
        // Nothing of the tool is known to the policy but its name: no hint opens it.
        let call = mcp("github", "get_issue");
        let decision = policy(Profile::Auto, "").evaluate("mcp__github__get_issue", &call);
        assert!(matches!(decision, Decision::Ask(_)));
    }

    #[test]
    fn a_rule_on_one_tool() {
        let call = mcp("github", "create_issue");
        let other = mcp("github", "list_issues");
        let allow = policy(Profile::Strict, &rule_on(ISSUE, "*", "allow"));
        assert_eq!(allow.evaluate(ISSUE, &call), Decision::Allow);
        assert!(matches!(
            allow.evaluate("mcp__github__list_issues", &other),
            Decision::Ask(_)
        ));
        let deny = policy(Profile::Yolo, &rule_on(ISSUE, "*", "deny"));
        assert!(matches!(deny.evaluate(ISSUE, &call), Decision::Deny(_)));
        assert_eq!(
            deny.evaluate("mcp__github__list_issues", &other),
            Decision::Allow
        );
    }

    #[test]
    fn a_rule_on_a_whole_server() {
        let call = mcp("github", "create_issue");
        let other_server = mcp("docs", "create_issue");
        let allow = policy(Profile::Strict, &rule_on("mcp__github", "*", "allow"));
        assert_eq!(allow.evaluate(ISSUE, &call), Decision::Allow);
        assert!(matches!(
            allow.evaluate("mcp__docs__create_issue", &other_server),
            Decision::Ask(_)
        ));
        // The pattern is the name the server gave.
        let some = policy(Profile::Strict, &rule_on("mcp__github", "get_*", "allow"));
        assert_eq!(
            some.evaluate("mcp__github__get_issue", &mcp("github", "get_issue")),
            Decision::Allow
        );
        assert!(matches!(some.evaluate(ISSUE, &call), Decision::Ask(_)));
        let deny = policy(Profile::Yolo, &rule_on("mcp__github", "*", "deny"));
        assert!(matches!(deny.evaluate(ISSUE, &call), Decision::Deny(_)));
        assert_eq!(
            deny.evaluate("mcp__docs__create_issue", &other_server),
            Decision::Allow
        );
    }

    #[test]
    fn an_ask_rule_forces_the_human_even_in_yolo() {
        let call = mcp("github", "create_issue");
        for tool in [ISSUE, "mcp__github"] {
            let rules = rule_on(tool, "*", "ask") + &rule_on(ISSUE, "*", "allow");
            let policy = policy(Profile::Yolo, &rules);
            assert!(matches!(policy.evaluate(ISSUE, &call), Decision::Ask(_)));
            assert!(policy.needs_human(ISSUE, &call));
        }
        assert!(!policy(Profile::Smart, "").needs_human(ISSUE, &call));
    }

    #[test]
    fn deny_beats_allow_for_mcp() {
        let call = mcp("github", "create_issue");
        let rules = [
            (
                rule_on(ISSUE, "*", "allow"),
                rule_on("mcp__github", "*", "deny"),
            ),
            (
                rule_on("mcp__github", "*", "allow"),
                rule_on(ISSUE, "*", "deny"),
            ),
            (rule_on(ISSUE, "*", "deny"), rule_on(ISSUE, "*", "allow")),
        ];
        for (a, b) in rules {
            for profile in [Profile::Yolo, Profile::Strict] {
                let decision = policy(profile, &(a.clone() + &b)).evaluate(ISSUE, &call);
                assert!(matches!(decision, Decision::Deny(_)), "{a}{b}");
            }
        }
    }

    #[test]
    fn rules_of_other_tools_do_not_reach_mcp_and_the_reverse() {
        let call = mcp("github", "create_issue");
        // `allow` on shell or on a name that only looks alike grants nothing.
        for tool in ["shell", "mcp__git", "mcp__github__create"] {
            let policy = policy(Profile::Strict, &rule_on(tool, "*", "allow"));
            assert!(
                matches!(policy.evaluate(ISSUE, &call), Decision::Ask(_)),
                "{tool}"
            );
        }
        // And a server rule does not touch a built-in tool.
        let policy = policy(Profile::Strict, &rule_on("mcp__github", "*", "allow"));
        assert!(matches!(
            policy.evaluate("shell", &Access::Shell("make".into())),
            Decision::Ask(_)
        ));
    }

    #[test]
    fn the_web_by_profile_and_rules() {
        let accesses = [
            (
                "http_fetch",
                Access::Network("https://example.org/a".into()),
            ),
            ("web_search", Access::Network("search: rust news".into())),
        ];
        let rules = [
            ("", [None, None]),
            ("http_fetch", [Some("deny"), None]),
            ("web_search", [None, Some("deny")]),
            ("http_fetch", [Some("ask"), None]),
            ("web_search", [None, Some("ask")]),
            ("http_fetch", [Some("allow"), None]),
            ("web_search", [None, Some("allow")]),
        ];
        let free = |profile: Profile| matches!(profile, Profile::Auto | Profile::Yolo);
        for profile in [
            Profile::Strict,
            Profile::Auto,
            Profile::Smart,
            Profile::Yolo,
        ] {
            for (i, (tool, access)) in accesses.iter().enumerate() {
                // No rule: free in `auto` and `yolo`, a question in `smart` (the
                // judge answers it) and in `strict`.
                let got = policy(profile, "").evaluate(tool, access);
                match free(profile) {
                    true => assert_eq!(got, Decision::Allow, "{profile:?} {tool}"),
                    false => assert!(
                        matches!(got, Decision::Ask(_)),
                        "{profile:?} {tool}: {got:?}"
                    ),
                }
                // A rule of the user on this tool wins, in every profile; on the
                // other tool it changes nothing.
                for (named, actions) in &rules[1..] {
                    let Some(action) = actions[i] else {
                        let got = policy(profile, &rule(named, "deny")).evaluate(tool, access);
                        assert_eq!(got, policy(profile, "").evaluate(tool, access));
                        continue;
                    };
                    let got = policy(profile, &rule(named, action)).evaluate(tool, access);
                    match action {
                        "deny" => assert!(matches!(got, Decision::Deny(_)), "{profile:?} {tool}"),
                        "ask" => assert!(matches!(got, Decision::Ask(_)), "{profile:?} {tool}"),
                        _ => assert_eq!(got, Decision::Allow, "{profile:?} {tool}"),
                    }
                }
            }
        }
    }

    #[test]
    fn an_ask_rule_on_the_web_is_not_settled_by_the_judge() {
        let policy = policy(Profile::Smart, &rule("web_search", "ask"));
        let access = Access::Network("search: x".into());
        assert!(policy.needs_human("web_search", &access));
        assert!(!self::policy(Profile::Smart, "").needs_human("web_search", &access));
    }

    #[test]
    fn other_tools_are_unchanged() {
        let policy = policy(Profile::Auto, "");
        let ws = PathBuf::from("/nowhere/project/a.txt");
        assert_eq!(
            policy.evaluate("read", &Access::Read(ws.clone())),
            Decision::Allow
        );
        assert_eq!(
            policy.evaluate("write", &Access::Write(ws)),
            Decision::Allow
        );
        // The web is free in `auto`.
        assert_eq!(
            policy.evaluate("http_fetch", &Access::Network("https://x".into())),
            Decision::Allow
        );
        assert_eq!(
            policy.evaluate("doc_read", &Access::Talk(String::new())),
            Decision::Allow
        );
        assert!(matches!(
            policy.evaluate("shell", &Access::Shell("make".into())),
            Decision::Ask(_)
        ));
        assert!(matches!(
            self::policy(Profile::Strict, "")
                .evaluate("write", &Access::Write("/nowhere/project/b".into())),
            Decision::Ask(_)
        ));
        assert_eq!(
            self::policy(Profile::Yolo, "").evaluate("shell", &Access::Shell("make".into())),
            Decision::Allow
        );
    }
}
