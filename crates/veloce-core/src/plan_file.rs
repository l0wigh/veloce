//! The file of a plan. The server writes it, never the bot, and a link planted
//! beforehand (in `.veloce`, in `.veloce/plans`, or as the file itself) is never
//! followed: every step is opened from the one before, without following a
//! link, so that nothing can be swapped between a check and the write.

use std::ffi::CString;
use std::fs::File;
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Longest plan, in characters.
pub(crate) const MAX_PLAN: usize = 20_000;
/// Longest title, in characters.
pub(crate) const MAX_TITLE: usize = 200;
/// Longest slug, in bytes.
const MAX_SLUG: usize = 48;
/// Folders under the project, in order.
const FOLDERS: [&str; 2] = [".veloce", "plans"];

/// `[a-z0-9-]` from the title: no `/`, no `.`, never empty.
pub(crate) fn slug(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if slug.len() >= MAX_SLUG {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "plan".into()
    } else {
        slug.into()
    }
}

/// `YYYY-MM-DD` of a Unix time, in UTC.
pub(crate) fn date(seconds: u64) -> String {
    // Howard Hinnant's `civil_from_days`.
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A name written by this module: what a plan file is called.
fn is_own_name(name: &str) -> bool {
    name.strip_suffix(".md").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= MAX_SLUG + 16
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

fn c_name(name: &str) -> Result<CString, String> {
    CString::new(name).map_err(|_| "invalid name".to_owned())
}

fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

/// Opens `name` under `parent`, creating the folder if it is missing; a link
/// or anything but a folder is refused.
fn folder(parent: &OwnedFd, name: &str) -> Result<OwnedFd, String> {
    use std::os::fd::AsRawFd;
    let refused = |why: &dyn std::fmt::Display| {
        format!("the plan cannot be saved: `{name}` is not a plain folder ({why})")
    };
    let c = c_name(name)?;
    // SAFETY: valid descriptor and NUL-terminated name.
    let made = unsafe { libc::mkdirat(parent.as_raw_fd(), c.as_ptr(), 0o755) };
    if made != 0 {
        let e = last_error();
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(refused(&e));
        }
    }
    let flags =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: as above; the descriptor returned is owned from here on.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), c.as_ptr(), flags) };
    if fd < 0 {
        return Err(refused(&last_error()));
    }
    // SAFETY: `fd` was just opened and nobody else holds it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Opens a file of `dir`, never through a link. `fresh` fails if it exists.
fn open_file(dir: &OwnedFd, name: &str, fresh: bool) -> std::io::Result<File> {
    use std::os::fd::AsRawFd;
    let c = CString::new(name).map_err(|e| std::io::Error::other(e.to_string()))?;
    let flags = if fresh {
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL
    } else {
        libc::O_WRONLY
    } | libc::O_NOFOLLOW
        | libc::O_NONBLOCK // a planted FIFO must not hang the open (ENXIO instead)
        | libc::O_CLOEXEC;
    // SAFETY: valid descriptor and NUL-terminated name.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), flags, 0o644) };
    if fd < 0 {
        return Err(last_error());
    }
    // SAFETY: `fd` was just opened and nobody else holds it.
    Ok(File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
}

/// What the plan file looks like.
fn content(title: &str, plan: &str) -> String {
    format!("# {title}\n\n{}\n", plan.trim_end())
}

/// Writes the plan under `project`, in `.veloce/plans/`, and returns its path
/// (under `project` as given, not resolved). With `previous`, the path of the
/// earlier version, the same file is written again if it is still one of ours;
/// else a new name is taken that no file has.
pub(crate) fn write(
    project: &Path,
    previous: Option<&str>,
    day: &str,
    title: &str,
    plan: &str,
) -> Result<PathBuf, String> {
    // The project is the folder the human gave: its own links are theirs.
    let root = project
        .canonicalize()
        .map_err(|e| format!("the plan cannot be saved: {}: {e}", project.display()))?;
    let c = CString::new(root.as_os_str().as_bytes()).map_err(|_| "invalid folder".to_owned())?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    // SAFETY: NUL-terminated path.
    let fd = unsafe { libc::open(c.as_ptr(), flags) };
    if fd < 0 {
        return Err(format!(
            "the plan cannot be saved: {}: {}",
            project.display(),
            last_error()
        ));
    }
    // SAFETY: `fd` was just opened and nobody else holds it.
    let mut dir = unsafe { OwnedFd::from_raw_fd(fd) };
    for name in FOLDERS {
        dir = folder(&dir, name)?;
    }
    let folder_path = project.join(FOLDERS[0]).join(FOLDERS[1]);
    let body = content(title, plan);
    // The earlier version, if its file is where and what we wrote.
    let again = previous
        .map(Path::new)
        .filter(|p| p.parent() == Some(folder_path.as_path()))
        .and_then(|p| p.file_name()?.to_str())
        .filter(|n| is_own_name(n));
    if let Some(name) = again {
        match open_file(&dir, name, false) {
            Ok(file) => return rewrite(file, &body, folder_path.join(name)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Deleted since: written again under the same name.
                let file = open_file(&dir, name, true).map_err(|e| failed(name, &e))?;
                return rewrite(file, &body, folder_path.join(name));
            }
            Err(e) => return Err(failed(name, &e)),
        }
    }
    let base = format!("{day}-{}", slug(title));
    for n in 1..100 {
        let name = if n == 1 {
            format!("{base}.md")
        } else {
            format!("{base}-{n}.md")
        };
        match open_file(&dir, &name, true) {
            Ok(file) => return rewrite(file, &body, folder_path.join(name)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(failed(&name, &e)),
        }
    }
    Err("the plan cannot be saved: too many plans with this title today".into())
}

fn failed(name: &str, e: &std::io::Error) -> String {
    format!("the plan cannot be saved: {name}: {e} (a link, maybe: none is followed)")
}

/// Writes in a file opened without following a link: it must be a regular file
/// with no other name, else it could be the file of someone else.
fn rewrite(mut file: File, body: &str, path: PathBuf) -> Result<PathBuf, String> {
    let meta = file
        .metadata()
        .map_err(|e| format!("the plan cannot be saved: {e}"))?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(format!(
            "the plan cannot be saved: {} is not a plain file of its own",
            path.display()
        ));
    }
    file.set_len(0)
        .and_then(|()| file.write_all(body.as_bytes()))
        .and_then(|()| file.flush())
        .map_err(|e| format!("the plan cannot be saved: {}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_safe() {
        assert_eq!(slug("Export CSV, v2!"), "export-csv-v2");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("é€"), "plan");
        assert_eq!(slug(""), "plan");
        assert!(slug(&"a".repeat(500)).len() <= MAX_SLUG);
        assert!(
            slug("a/b\\c..d\0e")
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-')
        );
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_797_552_000), "2026-12-18");
        assert_eq!(date(951_782_400), "2000-02-29");
    }

    use std::os::unix::fs::symlink;

    /// A project folder and a folder outside of it, which nothing may touch.
    struct Place {
        project: PathBuf,
        outside: PathBuf,
    }

    fn place(name: &str) -> Place {
        let root =
            std::env::temp_dir().join(format!("veloce-planfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (project, outside) = (root.join("project"), root.join("outside"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        Place { project, outside }
    }

    fn untouched(outside: &Path) {
        let names: Vec<_> = std::fs::read_dir(outside)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        let allowed = ["secret"];
        assert!(
            names.iter().all(|n| allowed.contains(&n.as_str())),
            "something was written outside: {names:?}"
        );
        if let Ok(secret) = std::fs::read_to_string(outside.join("secret")) {
            assert_eq!(secret, "precious");
        }
    }

    #[test]
    fn writes_under_the_project_and_writes_the_same_file_again() {
        let p = place("plain");
        let first = write(&p.project, None, "2026-12-18", "Export CSV", "step one").unwrap();
        assert_eq!(
            first,
            p.project.join(".veloce/plans/2026-12-18-export-csv.md")
        );
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "# Export CSV\n\nstep one\n"
        );
        // A new version, even under another title, is the same file, and
        // shorter content leaves nothing of the old one.
        let again = write(&p.project, first.to_str(), "2026-12-19", "Another", "two").unwrap();
        assert_eq!(again, first);
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "# Another\n\ntwo\n"
        );
        // Another plan with the same title the same day does not replace it.
        let other = write(&p.project, None, "2026-12-18", "Export CSV", "x").unwrap();
        assert_ne!(other, first);
        assert!(other.to_string_lossy().ends_with("export-csv-2.md"));
        assert!(std::fs::read_to_string(&first).unwrap().contains("two"));
    }

    #[test]
    fn a_title_cannot_leave_the_folder() {
        let p = place("slug");
        for title in ["../../outside/x", "/etc/passwd", "a/../../b", "..", "x\0y"] {
            let path = write(&p.project, None, "2026-12-18", title, "x").unwrap();
            assert_eq!(path.parent().unwrap(), p.project.join(".veloce/plans"));
            let name = path.file_name().unwrap().to_str().unwrap();
            assert!(
                name.starts_with("2026-12-18-") && name.ends_with(".md"),
                "{name}"
            );
            assert!(!name[..name.len() - 3].contains(['/', '.']), "{name}");
        }
        untouched(&p.outside);
    }

    #[test]
    fn a_link_for_dot_veloce_is_not_followed() {
        let p = place("link-veloce");
        symlink(&p.outside, p.project.join(".veloce")).unwrap();
        let e = write(&p.project, None, "2026-12-18", "t", "x").unwrap_err();
        assert!(e.contains(".veloce"), "{e}");
        untouched(&p.outside);
        assert!(!p.outside.join("plans").exists());
    }

    #[test]
    fn a_link_for_the_plans_folder_is_not_followed() {
        let p = place("link-plans");
        std::fs::create_dir(p.project.join(".veloce")).unwrap();
        symlink(&p.outside, p.project.join(".veloce/plans")).unwrap();
        let e = write(&p.project, None, "2026-12-18", "t", "x").unwrap_err();
        assert!(e.contains("plans"), "{e}");
        untouched(&p.outside);
    }

    #[test]
    fn a_dangling_link_for_a_folder_is_not_followed_either() {
        let p = place("link-dangling");
        symlink(p.outside.join("nowhere"), p.project.join(".veloce")).unwrap();
        assert!(write(&p.project, None, "2026-12-18", "t", "x").is_err());
        assert!(!p.outside.join("nowhere").exists());
    }

    #[test]
    fn a_file_where_a_folder_is_expected_is_refused() {
        let p = place("file-veloce");
        std::fs::write(p.project.join(".veloce"), "").unwrap();
        assert!(write(&p.project, None, "2026-12-18", "t", "x").is_err());
    }

    #[test]
    fn a_link_for_the_file_is_not_followed() {
        let p = place("link-file");
        let secret = p.outside.join("secret");
        std::fs::write(&secret, "precious").unwrap();
        let folder = p.project.join(".veloce/plans");
        std::fs::create_dir_all(&folder).unwrap();
        // For a new plan: the name is taken, by a link.
        symlink(&secret, folder.join("2026-12-18-t.md")).unwrap();
        let path = write(&p.project, None, "2026-12-18", "t", "x").unwrap();
        // Not followed: the next name is taken.
        assert!(path.to_string_lossy().ends_with("2026-12-18-t-2.md"));
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "precious");
        // For a new version: the file of the plan was replaced by a link.
        std::fs::remove_file(&path).unwrap();
        symlink(&secret, &path).unwrap();
        let e = write(&p.project, path.to_str(), "2026-12-18", "t", "x").unwrap_err();
        assert!(e.contains("cannot be saved"), "{e}");
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "precious");
        // A dangling link, too: nothing is created at its end.
        std::fs::remove_file(&path).unwrap();
        symlink(p.outside.join("created"), &path).unwrap();
        assert!(write(&p.project, path.to_str(), "2026-12-18", "t", "x").is_err());
        assert!(!p.outside.join("created").exists());
        untouched(&p.outside);
    }

    #[test]
    fn a_planted_fifo_is_refused_without_blocking() {
        let p = place("fifo");
        let folder = p.project.join(".veloce/plans");
        std::fs::create_dir_all(&folder).unwrap();
        let fifo = |path: &Path| {
            let c = CString::new(path.as_os_str().as_bytes()).unwrap();
            // SAFETY: NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        };
        let path = folder.join("2026-12-18-t.md");
        fifo(&path);
        let (project, shown) = (p.project.clone(), path.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // A new version of a plan whose file was replaced by a FIFO.
            let again = write(&project, shown.to_str(), "2026-12-18", "t", "x");
            let _ = tx.send(again);
        });
        let again = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the write hangs on a FIFO");
        assert!(again.is_err(), "{again:?}");
        // A new plan whose name is taken by a FIFO takes the next name.
        let (project, (tx, rx)) = (p.project.clone(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            let _ = tx.send(write(&project, None, "2026-12-18", "t", "x"));
        });
        let next = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the write hangs on a FIFO")
            .unwrap();
        assert!(next.to_string_lossy().ends_with("2026-12-18-t-2.md"));
        // A FIFO for a folder is refused too.
        let q = place("fifo-folder");
        fifo(&q.project.join(".veloce"));
        let (project, (tx, rx)) = (q.project.clone(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            let _ = tx.send(write(&project, None, "2026-12-18", "t", "x"));
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_secs(5))
                .expect("the write hangs on a FIFO")
                .is_err()
        );
    }

    #[test]
    fn a_file_with_another_name_is_not_rewritten() {
        let p = place("hard");
        let secret = p.outside.join("secret");
        std::fs::write(&secret, "precious").unwrap();
        let folder = p.project.join(".veloce/plans");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("2026-12-18-t.md");
        std::fs::hard_link(&secret, &path).unwrap();
        let e = write(&p.project, path.to_str(), "2026-12-18", "t", "x").unwrap_err();
        assert!(e.contains("not a plain file of its own"), "{e}");
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "precious");
    }

    #[test]
    fn a_previous_path_that_is_not_ours_is_not_used() {
        let p = place("elsewhere");
        let secret = p.outside.join("secret");
        std::fs::write(&secret, "precious").unwrap();
        for earlier in [
            secret.to_str().unwrap().to_owned(),
            p.project.join("README.md").to_str().unwrap().to_owned(),
            p.project
                .join(".veloce/plans/../x.md")
                .to_str()
                .unwrap()
                .to_owned(),
            p.project
                .join(".veloce/plans/UP.md")
                .to_str()
                .unwrap()
                .to_owned(),
        ] {
            let path = write(&p.project, Some(&earlier), "2026-12-18", "t", "x").unwrap();
            assert_eq!(path.parent().unwrap(), p.project.join(".veloce/plans"));
            assert_ne!(path.to_str().unwrap(), earlier);
        }
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "precious");
        assert!(!p.project.join("README.md").exists());
    }

    #[test]
    fn a_project_folder_that_is_a_link_is_the_humans_choice() {
        let p = place("link-project");
        let link = p.outside.join("..").join("alias");
        symlink(&p.project, &link).unwrap();
        let path = write(&link, None, "2026-12-18", "t", "x").unwrap();
        assert!(path.starts_with(&link));
        assert!(p.project.join(".veloce/plans/2026-12-18-t.md").exists());
    }
}
