#![cfg(debug_assertions)] // `init` below needs no key; kept with the other CLI tests

//! What the commands print on a pipe: symbols and aligned columns, never a
//! color, and `--json` untouched.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn home(test: &str) -> PathBuf {
    let dir =
        PathBuf::from("/var/tmp").join(format!("veloce-cli-out-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn veloce(home: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(args)
        .env("HOME", home)
        .env("VELOCE_HOME", home.join("veloce"))
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .current_dir(home)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn bot(home: &Path, name: &str, model: &str) {
    let dir = home.join("veloce/bots");
    std::fs::create_dir_all(&dir).unwrap();
    let spec = format!("name='{name}'\nprovider='mock'\nmodel='{model}'\n");
    std::fs::write(dir.join(format!("{name}.toml")), spec).unwrap();
}

#[test]
fn bot_list_aligns_the_columns_without_color() {
    let home = home("bots");
    bot(&home, "a", "m1");
    bot(&home, "longname", "m2");
    let out = veloce(&home, &["bot", "list"], &[("NO_COLOR", "")]);
    assert!(out.status.success());
    assert_eq!(text(&out), "a         mock/m1\nlongname  mock/m2\n");
}

#[test]
fn no_color_codes_on_a_pipe_whatever_the_environment() {
    let home = home("pipe");
    bot(&home, "a", "m1");
    for envs in [&[][..], &[("NO_COLOR", "1")], &[("CLICOLOR_FORCE", "1")]] {
        for args in [
            &["bot", "list"][..],
            &["doctor"],
            &["provider", "list"],
            &["login"],
        ] {
            let out = veloce(&home, args, envs);
            assert!(!text(&out).contains('\x1b'), "{args:?} {envs:?}");
        }
    }
}

#[test]
fn doctor_marks_each_check_and_warns_about_an_unknown_field() {
    let home = home("doctor");
    bot(&home, "a", "m1");
    std::fs::write(
        home.join("veloce/config.toml"),
        "foo = 1\n[providers.mock]\nkind = 'mock'\n[web]\nbar = true\n",
    )
    .unwrap();
    let out = veloce(&home, &["doctor"], &[]);
    let text = text(&out);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.iter().all(|l| l.starts_with(['✓', '!', '✗'])),
        "{text}"
    );
    let warning = |field: &str, section: &str| {
        lines
            .iter()
            .any(|l| l.starts_with('!') && l.contains(field) && l.contains(section))
    };
    assert!(warning("foo", "config.toml"), "{text}");
    assert!(warning("bar", "[web]"), "{text}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with('✓') && l.contains("config:")),
        "{text}"
    );
}

#[test]
fn doctor_json_has_no_symbol_and_no_color() {
    let home = home("json");
    bot(&home, "a", "m1");
    let out = veloce(&home, &["doctor", "--json"], &[]);
    let text = text(&out);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(json.is_array() || json.is_object());
    assert!(!text.contains('\x1b'));
    assert!(!text.contains('✓') && !text.contains('✗'), "{text}");
}

#[test]
fn a_config_with_an_unknown_field_still_starts_other_commands() {
    let home = home("tolerant");
    bot(&home, "a", "m1");
    std::fs::write(home.join("veloce/config.toml"), "foo = 1\n").unwrap();
    let out = veloce(&home, &["bot", "list"], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(text(&out), "a  mock/m1\n");
}

#[test]
fn a_wrong_type_in_the_config_is_still_an_error() {
    let home = home("typed");
    std::fs::write(home.join("veloce/config.toml"), "lang = 3\n").unwrap_or_else(|_| {
        std::fs::create_dir_all(home.join("veloce")).unwrap();
        std::fs::write(home.join("veloce/config.toml"), "lang = 3\n").unwrap();
    });
    let out = veloce(&home, &["bot", "list"], &[]);
    assert!(!out.status.success());
}

#[test]
fn export_and_import_confirm_with_a_check_mark() {
    let home = home("backup");
    bot(&home, "a", "m1");
    let file = home.join("out.json");
    let file = file.to_str().unwrap();
    let out = veloce(&home, &["export", file], &[]);
    let said = text(&out);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(said.starts_with("✓ Written: "), "{said}");
    let out = veloce(&home, &["import", file, "--yes"], &[]);
    let said = text(&out);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(said.contains("✓ Imported."), "{said}");
}

#[test]
fn memory_and_conv_list_nothing_without_failing() {
    let home = home("empty");
    bot(&home, "a", "m1");
    for args in [&["memory", "list"][..], &["conv"]] {
        let out = veloce(&home, args, &[]);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(text(&out), "", "{args:?}");
    }
}
