//! `<veloce dir>/env`: variables such as API keys, for the CLI and the service.
//!
//! The file is read, not run: `KEY=value` lines, comments, optional quotes and
//! `export`, without any expansion.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write as _};
use std::path::Path;

use anyhow::{Result, bail};
use veloce_i18n::t;

/// Sets the variables of the file that the environment does not already have.
/// A file that cannot be used is reported and ignored: it must not make every
/// command fail. Call it before any thread exists.
pub fn load(global: &Path) -> Result<()> {
    let path = global.join("env");
    let (variables, warnings) = read(&path);
    for warning in warnings {
        eprintln!("{warning}");
    }
    for (name, value) in variables {
        if std::env::var_os(&name).is_none() {
            // SAFETY: no other thread exists yet (see `main`).
            unsafe { std::env::set_var(name, value) };
        }
    }
    Ok(())
}

/// Writes `name=value`, replacing an earlier line for it. The file stays private.
pub(crate) fn set(global: &Path, name: &str, value: &str) -> Result<()> {
    let line = match value {
        v if !v.contains([' ', '#', '"', '\'', '\n', '\r', '\0']) => format!("{name}={v}"),
        v if !v.contains(['"', '\n', '\r', '\0']) => format!("{name}=\"{v}\""),
        _ => bail!(t!("envfile.bad_value", name = name)),
    };
    let path = global.join("env");
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut lines: Vec<&str> = old
        .lines()
        .filter(|l| !matches!(parse(l), Ok(Some((n, _))) if n == name))
        .collect();
    lines.push(&line);
    std::fs::create_dir_all(global)?;
    // Written aside, so that the keys are never exposed nor half written.
    let staged = global.join("env.new");
    // A leftover would keep its own permissions.
    let _ = std::fs::remove_file(&staged);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&staged)?;
    file.write_all(format!("{}\n", lines.join("\n")).as_bytes())?;
    std::fs::rename(&staged, &path)?;
    Ok(())
}

/// Names the file gives a value to.
pub(crate) fn defined(global: &Path) -> BTreeSet<String> {
    let (variables, _) = read(&global.join("env"));
    variables
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, _)| name)
        .collect()
}

/// Variables of the file, and what to tell the user about it.
fn read(path: &Path) -> (BTreeMap<String, String>, Vec<String>) {
    let mut variables = BTreeMap::new();
    let mut warnings = Vec::new();
    match content(path) {
        Ok(Some(text)) => {
            for (index, line) in text.lines().enumerate() {
                match parse(line) {
                    Ok(Some((name, value))) => {
                        variables.insert(name.to_owned(), value.to_owned());
                    }
                    Ok(None) => {}
                    // The line is not shown: it may hold a secret.
                    Err(()) => warnings.push(t!(
                        "envfile.bad_line",
                        path = path.display(),
                        line = index + 1
                    )),
                }
            }
        }
        Ok(None) => {}
        Err(warning) => warnings.push(warning),
    }
    (variables, warnings)
}

/// Content of the file; `None` if there is none.
fn content(path: &Path) -> Result<Option<String>, String> {
    let unreadable = |e: std::io::Error| t!("envfile.unreadable", path = path.display(), error = e);
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(e)),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if metadata.permissions().mode() & 0o066 != 0 {
            return Err(t!("envfile.exposed", path = path.display()));
        }
    }
    // Reading a pipe would block every command.
    if !metadata.is_file() {
        return Err(t!("envfile.not_a_file", path = path.display()));
    }
    std::fs::read_to_string(path).map(Some).map_err(unreadable)
}

/// One line; `Ok(None)` for a blank line or a comment.
fn parse(line: &str) -> Result<Option<(&str, &str)>, ()> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, value) = line.split_once('=').ok_or(())?;
    let (name, value) = (name.trim(), value.trim());
    let valid_name = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let value = match value.chars().next() {
        Some(quote @ ('"' | '\'')) => {
            let (inside, rest) = value[1..].split_once(quote).ok_or(())?;
            let rest = rest.trim_start();
            if !rest.is_empty() && !rest.starts_with('#') {
                return Err(());
            }
            inside
        }
        _ => value
            .split_once(" #")
            .map_or(value, |(before, _)| before.trim_end()),
    };
    // `set_var` panics on a NUL byte.
    (valid_name && !value.contains('\0'))
        .then_some(Some((name, value)))
        .ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let ok = |line| parse(line).unwrap();
        assert_eq!(ok(""), None);
        assert_eq!(ok("  # A=1"), None);
        assert_eq!(ok("A=1"), Some(("A", "1")));
        assert_eq!(ok("export A_2 = x=y # note"), Some(("A_2", "x=y")));
        assert_eq!(ok("A=\"a # b\" # note"), Some(("A", "a # b")));
        assert_eq!(ok("A='$HOME'"), Some(("A", "$HOME")));
        assert_eq!(ok("A="), Some(("A", "")));
        for bad in ["A", "=1", "1A=1", "A B=1", "A=\"x", "A='x' y", "A=\0"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_a_private_file_is_read() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("veloce-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("env");
        assert_eq!(read(&path), Default::default());

        std::fs::write(&path, "A=1\nsecret\nA=2\n").unwrap();
        let mode = |mode| {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o600);
        let (variables, warnings) = read(&path);
        assert_eq!(variables["A"], "2");
        assert_eq!(warnings.len(), 1);
        assert!(!warnings[0].contains("secret"));
        for exposed in [0o640, 0o604, 0o620] {
            mode(exposed);
            let (variables, warnings) = read(&path);
            assert!(variables.is_empty() && warnings.len() == 1);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
