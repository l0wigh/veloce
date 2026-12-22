use std::path::PathBuf;

use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-install-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `body` with a temporary home.
fn with_home<T>(name: &str, body: impl FnOnce(&Path) -> T) -> T {
    let home = temp(name);
    body(&home)
}

/// A script that does what the real installer does: puts `claude` in
/// `~/.local/bin`; and tries `sudo`, which must fail.
pub(crate) fn fake_installer(dir: &Path, body: &str) -> Installer {
    fake_installer_of(Program::Claude, dir, body)
}

pub(crate) fn fake_installer_of(program: Program, dir: &Path, body: &str) -> Installer {
    let file = dir.join("install.sh");
    std::fs::write(&file, body).unwrap();
    Installer {
        program,
        source: Source::File(file),
        shell: "sh".into(),
        // Neither the real home nor a real `claude`.
        home: Some(dir.to_owned()),
        path: Some("/usr/bin:/bin".into()),
    }
}

pub(crate) const GOOD: &str = "echo 'downloading'\n\
    printf '\\033[32mprogress\\033[0m 50%%\\r'\n\
    echo 'oops' >&2\n\
    if sudo true 2>/dev/null; then echo SUDO-RAN > \"$HOME/sudo-ran\"; fi\n\
    mkdir -p \"$HOME/.local/bin\"\n\
    printf '#!/bin/sh\\necho \"1.2.3 (Claude Code)\"\\n' > \"$HOME/.local/bin/claude\"\n\
    chmod 755 \"$HOME/.local/bin/claude\"\n\
    echo done\n";

fn block<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn installs_into_the_home_and_checks_the_version() {
    with_home("good", |home| {
        let installer = fake_installer(home, GOOD);
        let mut lines = Vec::new();
        let done = block(run(&installer, false, |l| lines.push(l))).unwrap();
        let claude = home.join(".local/bin/claude");
        assert_eq!(
            done,
            Done::Installed {
                path: claude.clone(),
                version: "1.2.3 (Claude Code)".into()
            }
        );
        assert!(claude.is_file());
        // Lines of both outputs, without colors nor empty lines.
        assert!(lines.contains(&"downloading".to_owned()), "{lines:?}");
        assert!(lines.contains(&"progress 50%".to_owned()), "{lines:?}");
        assert!(lines.contains(&"oops".to_owned()), "{lines:?}");
        assert!(lines.iter().all(|l| !l.contains('\u{1b}')));
        // `.local/bin` is not in this PATH: it is said.
        assert!(lines.last().unwrap().contains(".local/bin"), "{lines:?}");
        // `sudo` never worked.
        assert!(!home.join("sudo-ran").exists());
    });
}

#[test]
fn does_nothing_when_claude_is_there_unless_forced() {
    with_home("already", |home| {
        // A script that would leave a trace.
        let trace = "echo ran >> \"$HOME/trace\"\n".to_owned() + GOOD;
        let installer = fake_installer(home, &trace);
        block(run(&installer, false, |_| {})).unwrap();
        let again = block(run(&installer, false, |_| panic!("nothing must run"))).unwrap();
        assert!(matches!(again, Done::Already { .. }), "{again:?}");
        assert_eq!(
            std::fs::read_to_string(home.join("trace")).unwrap(),
            "ran\n"
        );
        let forced = block(run(&installer, true, |_| {})).unwrap();
        assert!(matches!(forced, Done::Installed { .. }));
        assert_eq!(
            std::fs::read_to_string(home.join("trace")).unwrap(),
            "ran\nran\n"
        );
    });
}

#[test]
fn a_failing_installer_is_an_error_and_installs_nothing() {
    with_home("fail", |home| {
        let installer = fake_installer(home, "echo broken >&2\nexit 3\n");
        let mut lines = Vec::new();
        let error = block(run(&installer, false, |l| lines.push(l))).unwrap_err();
        assert!(format!("{error:#}").contains('3'), "{error:#}");
        assert_eq!(lines, ["broken"]);
        assert!(installer.locate().is_none());
    });
}

#[test]
fn an_installer_that_leaves_no_claude_is_an_error() {
    with_home("nothing", |home| {
        let installer = fake_installer(home, "echo fine\n");
        let error = block(run(&installer, false, |_| {})).unwrap_err();
        assert!(format!("{error:#}").contains(".local/bin"), "{error:#}");
    });
}

#[test]
fn a_claude_that_does_not_answer_is_an_error() {
    with_home("mute", |home| {
        let script = "mkdir -p \"$HOME/.local/bin\"\n\
            printf '#!/bin/sh\\nexit 1\\n' > \"$HOME/.local/bin/claude\"\n\
            chmod 755 \"$HOME/.local/bin/claude\"\n";
        let installer = fake_installer(home, script);
        let error = block(run(&installer, false, |_| {})).unwrap_err();
        assert!(format!("{error:#}").contains("--version"), "{error:#}");
    });
}

#[test]
fn only_https_is_downloaded() {
    let source = Source::Url("http://claude.ai/install.sh".into());
    let error = block(fetch(&source)).unwrap_err();
    assert!(error.to_string().contains("HTTPS"), "{error}");
    assert!(INSTALLER_URL.starts_with("https://claude.ai/"));
    assert!(
        matches!(Installer::official(Program::Claude).source, Source::Url(u) if u == INSTALLER_URL)
    );
}

#[test]
fn one_installation_at_a_time() {
    let busy = Busy::default();
    let first = busy.begin(Program::Claude).unwrap();
    assert_eq!(busy.running(), Some(Program::Claude));
    // Not even the other program.
    assert!(busy.begin(Program::Vibe).is_none());
    assert!(busy.begin(Program::Claude).is_none());
    drop(first);
    assert_eq!(busy.running(), None);
    assert!(busy.begin(Program::Vibe).is_some());
}

#[test]
fn lines_lose_colors_and_control_characters() {
    assert_eq!(
        clean(b"\x1b[1;32mok\x1b[0m\x07 done"),
        Some("ok done".into())
    );
    assert_eq!(clean(b"  \x1b[2K  "), None);
    assert_eq!(clean(b""), None);
}

#[test]
fn a_script_that_is_too_big_is_refused() {
    let dir = temp("big");
    let file = dir.join("big.sh");
    std::fs::write(&file, vec![b'#'; MAX_SCRIPT + 1]).unwrap();
    let error = block(fetch(&Source::File(file.clone()))).unwrap_err();
    assert!(error.to_string().contains("big"), "{error}");
}

#[test]
fn sudo_is_never_available_to_the_installer() {
    with_home("sudo", |home| {
        let installer = fake_installer(home, "sudo true\necho \"code=$?\"\n");
        let mut lines = Vec::new();
        // No claude comes out of it: an error, but the lines are there.
        let _ = block(run(&installer, false, |l| lines.push(l)));
        assert!(
            lines.contains(&"sudo is not available here".to_owned()),
            "{lines:?}"
        );
        assert!(lines.contains(&"code=1".to_owned()), "{lines:?}");
    });
}

fn vars(name: &str) -> Option<std::ffi::OsString> {
    match name {
        "VELOCE_TEST_CLAUDE_INSTALLER_URL" => Some("http://127.0.0.1/x.sh".into()),
        "VELOCE_TEST_CLAUDE_INSTALLER_FILE" => Some("/tmp/x.sh".into()),
        "VELOCE_TEST_CLAUDE_INSTALLER_SHELL" => Some("sh".into()),
        _ => None,
    }
}

#[test]
fn the_test_variables_change_the_installer_when_tests_are_on() {
    let installer = Installer::with_vars(Program::Claude, true, vars);
    assert!(matches!(installer.source, Source::File(f) if f == Path::new("/tmp/x.sh")));
    assert_eq!(installer.shell, "sh");
}

#[test]
fn the_test_variables_do_nothing_when_tests_are_off() {
    let installer = Installer::with_vars(Program::Claude, false, vars);
    assert!(matches!(installer.source, Source::Url(u) if u == INSTALLER_URL));
    assert_eq!(installer.shell, Installer::official(Program::Claude).shell);
}

/// What the installer of Vibe leaves: `vibe` and `vibe-acp` in `~/.local/bin`.
pub(crate) const GOOD_VIBE: &str = "echo 'Installing uv'\n\
    if sudo true 2>/dev/null; then echo SUDO-RAN > \"$HOME/sudo-ran\"; fi\n\
    mkdir -p \"$HOME/.local/bin\"\n\
    printf '#!/bin/sh\\necho \"vibe-acp 3.2.7\"\\n' > \"$HOME/.local/bin/vibe-acp\"\n\
    printf '#!/bin/sh\\necho \"vibe 3.2.7\"\\n' > \"$HOME/.local/bin/vibe\"\n\
    chmod 755 \"$HOME/.local/bin/vibe-acp\" \"$HOME/.local/bin/vibe\"\n\
    echo done\n";

#[test]
fn vibe_installs_both_programs_into_the_home() {
    with_home("vibe", |home| {
        let installer = fake_installer_of(Program::Vibe, home, GOOD_VIBE);
        let mut lines = Vec::new();
        let done = block(run(&installer, false, |l| lines.push(l))).unwrap();
        assert_eq!(
            done,
            Done::Installed {
                path: home.join(".local/bin/vibe-acp"),
                version: "vibe-acp 3.2.7".into()
            }
        );
        assert!(home.join(".local/bin/vibe").is_file());
        assert!(!home.join("sudo-ran").exists());
        assert!(done.message(Program::Vibe).contains("Mistral Vibe"));
        // The hint names the program that was looked for.
        assert!(lines.last().unwrap().contains("vibe-acp"), "{lines:?}");
        let again = block(run(&installer, false, |_| panic!("nothing must run"))).unwrap();
        assert!(matches!(again, Done::Already { .. }), "{again:?}");
    });
}

#[test]
fn vibe_installed_but_its_script_failing_on_the_path_is_fine() {
    with_home("vibe-path", |home| {
        // As the real script does when `~/.local/bin` is not in the `PATH`.
        let installer = fake_installer_of(Program::Vibe, home, &format!("{GOOD_VIBE}exit 1\n"));
        let done = block(run(&installer, false, |_| {})).unwrap();
        assert!(matches!(done, Done::Installed { .. }), "{done:?}");
    });
}

#[test]
fn a_failing_script_that_installs_nothing_is_an_error_for_vibe_too() {
    with_home("vibe-fail", |home| {
        let installer = fake_installer_of(Program::Vibe, home, "echo broken >&2\nexit 3\n");
        let error = block(run(&installer, false, |_| {})).unwrap_err();
        assert!(format!("{error:#}").contains('3'), "{error:#}");
        // `vibe` alone is not enough: the provider runs `vibe-acp`.
        let half = "mkdir -p \"$HOME/.local/bin\"\n\
            printf '#!/bin/sh\\necho 1\\n' > \"$HOME/.local/bin/vibe\"\n\
            chmod 755 \"$HOME/.local/bin/vibe\"\nexit 1\n";
        let installer = fake_installer_of(Program::Vibe, home, half);
        let error = block(run(&installer, false, |_| {})).unwrap_err();
        assert!(format!("{error:#}").contains("failed"), "{error:#}");
    });
}

#[test]
fn each_program_has_its_own_fixed_https_installer_and_test_variables() {
    let vibe = Installer::official(Program::Vibe);
    assert!(matches!(vibe.source, Source::Url(u) if u == "https://mistral.ai/vibe/install.sh"));
    // Variables of one program do nothing to the other.
    let installer = Installer::with_vars(Program::Vibe, true, vars);
    assert!(matches!(installer.source, Source::Url(u) if u == VIBE_INSTALLER_URL));
    let own = |name: &str| (name == "VELOCE_TEST_VIBE_INSTALLER_FILE").then(|| "/tmp/v.sh".into());
    let installer = Installer::with_vars(Program::Vibe, true, own);
    assert!(matches!(installer.source, Source::File(f) if f == Path::new("/tmp/v.sh")));
    assert_eq!(
        Program::of_kind(veloce_core::config::ProviderKind::MistralVibe),
        Some(Program::Vibe)
    );
    assert_eq!(
        Program::of_kind(veloce_core::config::ProviderKind::Anthropic),
        None
    );
}
