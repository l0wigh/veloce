//! Skills: know-how in `SKILL.md`, indexed in one line, loaded on demand,
//! and versioned at each write.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use veloce_memory::Store;

pub(crate) const MAX_BODY: usize = 8_000;
pub(crate) const MAX_DESCRIPTION: usize = 120;
/// Size of the index injected into the system prompt.
pub(crate) const MAX_INDEX: usize = 2_000;

/// Skills built into the binary, readable by all bots and not modifiable.
const CORE: &[(&str, &str)] = &[
    (
        "veloce-basics",
        include_str!("../skills/veloce-basics/SKILL.md"),
    ),
    (
        "veloce-team",
        include_str!("../skills/veloce-team/SKILL.md"),
    ),
    (
        "veloce-memory",
        include_str!("../skills/veloce-memory/SKILL.md"),
    ),
    (
        "veloce-docs",
        include_str!("../skills/veloce-docs/SKILL.md"),
    ),
];
/// Prefix reserved for built-in skills.
const RESERVED: &str = "veloce-";

fn reserved(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with(RESERVED)
}

fn description(text: &str) -> String {
    cut(&field(text, "description").unwrap_or_default())
}

/// On one line: a line break becomes a space, and does not join two words.
fn one_line(description: &str) -> String {
    let words = description.split(|c: char| c.is_whitespace() || c.is_control());
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A description as it is kept: one line, of bounded length.
fn cut(description: &str) -> String {
    let line = one_line(description);
    line.chars().take(MAX_DESCRIPTION).collect()
}

/// Whether [`cut`] loses the end of this description.
pub(crate) fn is_cut(description: &str) -> bool {
    one_line(description).chars().count() > MAX_DESCRIPTION
}

fn core_text(name: &str) -> Option<&'static str> {
    CORE.iter().find(|c| c.0 == name).map(|c| c.1)
}

/// Built-in skill, for the bots that have no access to the others.
pub fn load_core(name: &str) -> Result<String, String> {
    core_text(name)
        .map(str::to_owned)
        .ok_or_else(|| format!("unknown skill: {name}"))
}

/// The built-in skills alone, in the index format.
pub fn core_index() -> String {
    CORE.iter()
        .map(|(name, text)| format!("\n- {name}: {}", description(text)))
        .collect()
}

/// The built-in skills alone.
pub fn core_list() -> Vec<Skill> {
    CORE.iter()
        .map(|(name, text)| Skill {
            name: (*name).to_owned(),
            description: description(text),
            path: PathBuf::new(),
            project: false,
            core: true,
        })
        .collect()
}

/// The line the model is given when a message starts with `/name` and `name`
/// is one of `names`. Written for the model, so not translated; any other
/// `/word` gives nothing.
pub fn invoked(text: &str, names: &[String]) -> Option<String> {
    let word = text.strip_prefix('/')?.split_whitespace().next()?;
    names.iter().any(|n| n == word).then(|| {
        format!("The user asks you to follow the skill `{word}`: load it with skill_load first.")
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub project: bool,
    /// Built into the binary: no file.
    pub core: bool,
}

/// Skill locations; the project one wins.
#[derive(Debug, Clone)]
pub struct Skills {
    pub global: PathBuf,
    /// `<folder>/.veloce`, absent outside a project.
    pub project: Option<PathBuf>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Value of a key of the `---` header.
fn field(text: &str, key: &str) -> Option<String> {
    // A file written on Windows ends its lines with `\r\n`.
    let text = text.strip_prefix("---")?;
    let text = text.strip_prefix('\r').unwrap_or(text);
    let header = text.strip_prefix('\n')?.split("\n---").next()?;
    header.lines().find_map(|line| {
        let value = line.strip_prefix(key)?.strip_prefix(':')?;
        Some(value.trim().trim_matches('"').to_owned())
    })
}

/// Reads a skill without ever following a link: otherwise a cloned repository
/// could have an outside file read.
fn read(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let linked = [dir, path]
        .iter()
        .any(|p| p.symlink_metadata().is_ok_and(|m| m.is_symlink()));
    if linked {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

impl Skills {
    fn roots(&self) -> impl Iterator<Item = (PathBuf, bool)> {
        std::iter::once((self.global.join("skills"), false))
            .chain(self.project.iter().map(|p| (p.join("skills"), true)))
    }

    pub fn list(&self) -> Vec<Skill> {
        let mut found = BTreeMap::new();
        for (root, project) in self.roots() {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path().join("SKILL.md");
                let usable = valid_name(&name) && !reserved(&name);
                let Some(text) = usable.then(|| read(&path)).flatten() else {
                    continue;
                };
                let skill = Skill {
                    name: name.clone(),
                    description: description(&text),
                    path,
                    project,
                    core: false,
                };
                found.insert(name, skill);
            }
        }
        // Built-ins first: the index limit never cuts them.
        core_list().into_iter().chain(found.into_values()).collect()
    }

    pub fn find(&self, name: &str) -> Result<Skill, String> {
        self.list()
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("unknown skill: {name}"))
    }

    /// A skill that has a file and versions.
    fn editable(&self, name: &str) -> Result<Skill, String> {
        let skill = self.find(name)?;
        if skill.core {
            return Err(veloce_i18n::t!("core.skills.built_in", name = name));
        }
        Ok(skill)
    }

    pub fn load(&self, name: &str) -> Result<String, String> {
        if let Some(text) = core_text(name) {
            return Ok(text.to_owned());
        }
        read(&self.find(name)?.path).ok_or_else(|| format!("cannot read skill {name}"))
    }

    /// One line per skill, for the system prompt.
    pub fn index(&self) -> String {
        let line = |s: &Skill| format!("\n- {}: {}", s.name, s.description);
        let lines: Vec<String> = self.list().iter().map(line).collect();
        let all = lines.concat();
        if all.len() <= MAX_INDEX {
            return all;
        }
        let note = |left: usize| {
            format!("\n- ({left} more skills not listed: `skill_load` reads them by name)")
        };
        let mut index = String::new();
        let mut listed = 0;
        for line in &lines {
            // Room is kept for the note about those after this one.
            if index.len() + line.len() + note(lines.len() - listed - 1).len() > MAX_INDEX {
                break;
            }
            index.push_str(line);
            listed += 1;
        }
        index + &note(lines.len() - listed)
    }

    /// Creates or replaces a skill. Returns its version number.
    pub fn write(
        &self,
        store: &Store,
        author: &str,
        name: &str,
        description: &str,
        body: &str,
        global: bool,
    ) -> Result<usize, String> {
        if !valid_name(name) {
            return Err("name: letters, digits, - and _ only".into());
        }
        if reserved(name) {
            return Err(format!("names starting with {RESERVED} are built in"));
        }
        if body.len() > MAX_BODY {
            return Err(format!("content longer than {MAX_BODY} bytes"));
        }
        let description = cut(description);
        let root = if global {
            &self.global
        } else {
            self.project.as_ref().ok_or("no project folder here")?
        };
        let path = root.join("skills").join(name).join("SKILL.md");
        for part in [
            root.clone(),
            root.join("skills"),
            root.join("skills").join(name),
            path.clone(),
        ] {
            if part.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
                return Err("refusing to write through a symbolic link".into());
            }
        }
        let scope = if global { "global" } else { "project" };
        let version = self.save(store, &path, author, |version| {
            format!(
                "---\nname: {name}\ndescription: {description}\nscope: {scope}\n\
                 version: {version}\n---\n{}\n",
                body.trim()
            )
        })?;
        Ok(version)
    }

    fn save(
        &self,
        store: &Store,
        path: &Path,
        author: &str,
        content: impl FnOnce(usize) -> String,
    ) -> Result<usize, String> {
        let key = path.display().to_string();
        let mut history = store.skill_versions(&key)?;
        // A change made by hand becomes a version, so as not to lose it.
        if let Some(current) = read(path)
            && history.last().is_none_or(|v| v.content != current)
        {
            store.add_skill_version(&key, "(manual)", &current)?;
            history = store.skill_versions(&key)?;
        }
        let version = history.len() + 1;
        let content = content(version);
        let parent = path.parent().ok_or("invalid path")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        std::fs::write(path, &content).map_err(|e| e.to_string())?;
        store.add_skill_version(&key, author, &content)?;
        Ok(version)
    }

    /// Goes back to version `to`, by default the previous one.
    pub fn rollback(&self, store: &Store, name: &str, to: Option<usize>) -> Result<usize, String> {
        let skill = self.editable(name)?;
        let history = store.skill_versions(&skill.path.display().to_string())?;
        let current = read(&skill.path).unwrap_or_default();
        let target = match to {
            Some(n) => n.checked_sub(1).and_then(|i| history.get(i)),
            None => history.iter().rev().find(|v| v.content != current),
        };
        let content = target
            .ok_or_else(|| veloce_i18n::t!("core.skills.nothing_to_restore"))?
            .content
            .clone();
        self.save(store, &skill.path, "(rollback)", |_| content)
    }

    /// Differences between the previous version and the current one.
    pub fn diff(&self, store: &Store, name: &str) -> Result<String, String> {
        let skill = self.editable(name)?;
        let history = store.skill_versions(&skill.path.display().to_string())?;
        let current = read(&skill.path).unwrap_or_default();
        let previous = history
            .iter()
            .rev()
            .find(|v| v.content != current)
            .map_or("", |v| v.content.as_str());
        Ok(diff(previous, &current))
    }
}

/// Line by line differences (longest common subsequence).
fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut common = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if j >= b.len() || (i < a.len() && common[i + 1][j] >= common[i][j + 1]) {
            out.push_str(&format!("-{}\n", a[i]));
            i += 1;
        } else {
            out.push_str(&format!("+{}\n", b[j]));
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::subagent::AT_ONCE;
    use crate::team::{MAX_DEPTH, MAX_PINNED};

    /// The text of a built-in skill, on one line.
    fn flat(name: &str) -> String {
        let text = load_core(name).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_description_is_read_whatever_the_line_ends() {
        for text in [
            "---\nname: a\ndescription: Ship it\n---\nSteps",
            "---\r\nname: a\r\ndescription: Ship it\r\n---\r\nSteps",
        ] {
            assert_eq!(description(text), "Ship it", "{text:?}");
        }
        assert_eq!(cut("Ship\nthe app\r\n now"), "Ship the app now");
        assert!(!is_cut(&format!("{}\n", "a".repeat(MAX_DESCRIPTION))));
        assert!(is_cut(&"a".repeat(MAX_DESCRIPTION + 1)));
    }

    /// The figures the built-in skills give follow the code.
    #[test]
    fn the_built_in_skills_give_the_limits_of_the_code() {
        let memory = flat("veloce-memory");
        for figure in [
            format!("share {MAX_PINNED} bytes"),
            format!("{MAX_DESCRIPTION} characters at most"),
            format!("{MAX_BODY} bytes at most"),
            format!("holds {MAX_INDEX} bytes"),
        ] {
            assert!(memory.contains(&figure), "veloce-memory: {figure}");
        }
        let team = flat("veloce-team");
        assert_eq!(MAX_DEPTH, 3);
        assert!(team.contains("three deep at most"));
        let at_once = format!("{AT_ONCE} run at once");
        assert!(team.contains(&at_once), "veloce-team: {at_once}");

        // The limit of a tool result is private to its crate: seen by what it does.
        let longest = 16_000;
        let kept = |size| veloce_tools::truncate("a".repeat(size)).len() == size;
        assert!(kept(longest) && !kept(longest + 1));
        assert!(flat("veloce-basics").contains(&format!("longer than {longest} bytes")));
    }
}
