//! `veloce doctor`: checks the installation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use veloce_providers::CLAUDE_HIDDEN_ENV;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use veloce_core::config::{self, ProviderKind, UpdateConfig};
use veloce_core::{Config, Team};
use veloce_i18n::t;

use crate::{service, update, web};

const UPDATE_TIMEOUT: Duration = Duration::from_secs(10);
const CLAUDE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Ok,
    Warning,
    Error,
}

impl Status {
    /// Untranslated, for `--json`.
    fn id(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Warning => "warning",
            Status::Error => "error",
        }
    }

    fn label(self) -> String {
        match self {
            Status::Ok => t!("doctor.status.ok"),
            Status::Warning => t!("doctor.status.warning"),
            Status::Error => t!("doctor.status.error"),
        }
    }
}

struct Check {
    id: &'static str,
    /// Provider, bot or file the check is about.
    target: Option<String>,
    status: Status,
    message: String,
}

#[derive(Default)]
struct Report(Vec<Check>);

impl Report {
    fn add(&mut self, id: &'static str, target: Option<&str>, status: Status, message: String) {
        self.0.push(Check {
            id,
            target: target.map(str::to_owned),
            status,
            message,
        });
    }

    fn worst(&self) -> Status {
        self.0.iter().map(|c| c.status).max().unwrap_or(Status::Ok)
    }

    fn json(&self) -> Value {
        let checks: Vec<Value> = self
            .0
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "target": c.target,
                    "status": c.status.id(),
                    "message": c.message,
                })
            })
            .collect();
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "status": self.worst().id(),
            "checks": checks,
        })
    }
}

pub fn run(json: bool) -> Result<()> {
    let global = config::global_dir().context(t!("app.no_home"))?;
    let project = config::project_dir(&std::env::current_dir()?, &global);
    let mut report = Report::default();

    report.add(
        "version",
        None,
        Status::Ok,
        t!("doctor.version", version = env!("CARGO_PKG_VERSION")),
    );
    check_path(&mut report)?;
    let update = check_config(&mut report, &global, project.as_deref())?;
    if let Some(update) = update {
        check_update(&mut report, &update)?;
    }
    check_permissions(&mut report, &global);
    check_service(&mut report);
    check_web(&mut report, &global, &web::local_url(web::DEFAULT_PORT))?;

    if json {
        println!("{}", serde_json::to_string_pretty(&report.json())?);
    } else {
        for check in &report.0 {
            println!("{:<9} {}", check.status.label(), check.message);
        }
    }
    let errors = report.0.iter().filter(|c| c.status == Status::Error);
    let errors = errors.count();
    if errors > 0 {
        bail!(t!("doctor.failed", count = errors));
    }
    Ok(())
}

/// The program as the shell would find it: `name` itself if it is a path.
fn find_program(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let executable = |file: &Path| {
        let Ok(meta) = file.metadata() else {
            return false;
        };
        #[cfg(unix)]
        let runs = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
        #[cfg(not(unix))]
        let runs = true;
        meta.is_file() && runs
    };
    if name.contains(std::path::MAIN_SEPARATOR) {
        return Some(PathBuf::from(name)).filter(|p| executable(p));
    }
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|p| executable(p))
}

fn check_path(report: &mut Report) -> Result<()> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    let (status, message) = match find_program(&name, &path) {
        Some(found) if found.canonicalize().is_ok_and(|f| f == exe) => {
            (Status::Ok, t!("doctor.path.ok", path = found.display()))
        }
        Some(found) => (
            Status::Warning,
            t!(
                "doctor.path.other",
                found = found.display(),
                current = exe.display()
            ),
        ),
        None => (
            Status::Warning,
            t!("doctor.path.missing", current = exe.display()),
        ),
    };
    report.add("path", None, status, message);
    Ok(())
}

/// Checks the config, the bots and their providers; returns the update source.
fn check_config(
    report: &mut Report,
    global: &Path,
    project: Option<&Path>,
) -> Result<Option<UpdateConfig>> {
    let file = global.join("config.toml");
    let present = file.is_file();
    if !present {
        report.add(
            "config",
            None,
            Status::Error,
            t!("doctor.config.missing", path = file.display()),
        );
    }
    let config = match Config::load(global, project) {
        Ok(config) => config,
        Err(e) => {
            let message = t!("doctor.config.invalid", error = e);
            report.add("config", None, Status::Error, message);
            return Ok(None);
        }
    };
    // Without a config, every provider would be reported as unknown.
    if !present {
        return Ok(config.update);
    }
    report.add(
        "config",
        None,
        Status::Ok,
        t!("doctor.config.ok", path = file.display()),
    );

    let (status, message) = if config.bots.is_empty() {
        (Status::Warning, t!("doctor.bots.none"))
    } else {
        let names = config.bots.keys().cloned().collect::<Vec<_>>().join(", ");
        (Status::Ok, t!("doctor.bots.ok", names = names))
    };
    report.add("bots", None, status, message);

    let mut providers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for bot in config.bots.values() {
        if let Err(e) = config.persona(bot) {
            let message = t!("doctor.bots.invalid", name = bot.name, error = e);
            report.add("persona", Some(&bot.name), Status::Error, message);
        }
        providers.entry(&bot.provider).or_default().push(&bot.name);
    }
    for (name, bots) in providers {
        let (status, detail) = check_provider(&config, global, name)?;
        let message = t!(
            "doctor.provider.line",
            name = name,
            bots = bots.join(", "),
            detail = detail
        );
        report.add("provider", Some(name), status, message);
    }
    check_mcp(report, &config, global, project);
    Ok(config.update)
}

/// One line per MCP server: nothing is started nor contacted, only what can
/// be known from the declaration, the variables and the token files.
fn check_mcp(report: &mut Report, config: &Config, global: &Path, project: Option<&Path>) {
    let team = Team::new(global.to_owned(), project.map(Path::to_owned), None);
    let path = std::env::var_os("PATH").unwrap_or_default();
    for (name, server) in &config.mcp {
        let mut status = Status::Ok;
        let mut details: Vec<String> = Vec::new();
        let worse = |to: Status, status: &mut Status| *status = (*status).max(to);
        if let Some(command) = &server.command {
            if find_program(command, &path).is_some() {
                details.push(t!("doctor.mcp.command_ok", command = command));
            } else {
                worse(Status::Warning, &mut status);
                details.push(t!("doctor.mcp.command_missing", command = command));
            }
        }
        if let Some(url) = &server.url {
            if let Err(error) = veloce_mcp::check_url(url) {
                worse(Status::Error, &mut status);
                details.push(t!("doctor.mcp.url_refused", error = error));
            }
        }
        let missing: Vec<&str> = server
            .variables()
            .into_iter()
            .filter(|var| config::secret(var).is_none())
            .collect();
        if !missing.is_empty() {
            worse(Status::Warning, &mut status);
            details.push(t!("doctor.mcp.vars_missing", names = missing.join(", ")));
        }
        if server.auth.is_some() {
            let (spec, _) = team.mcp_spec(name, server);
            if config.web.public_url.is_none() {
                worse(Status::Warning, &mut status);
                details.push(t!("doctor.mcp.oauth_no_public_url"));
            }
            details.push(match team.mcp.oauth_state(&spec) {
                veloce_mcp::OAuthState::Connected { .. } => t!("doctor.mcp.oauth_connected"),
                veloce_mcp::OAuthState::Reconnect => {
                    worse(Status::Warning, &mut status);
                    t!("doctor.mcp.oauth_reconnect")
                }
                veloce_mcp::OAuthState::NotConnected => {
                    worse(Status::Warning, &mut status);
                    t!("doctor.mcp.oauth_not_connected")
                }
            });
        }
        let users: Vec<&str> = config
            .bots
            .values()
            .filter(|bot| bot.mcp.contains(name))
            .map(|bot| bot.name.as_str())
            .collect();
        details.push(if users.is_empty() {
            t!("doctor.mcp.unused")
        } else {
            t!("doctor.mcp.used", bots = users.join(", "))
        });
        let message = t!("doctor.mcp.line", name = name, detail = details.join("; "));
        report.add("mcp", Some(name), status, message);
    }
}

fn check_provider(config: &Config, global: &Path, name: &str) -> Result<(Status, String)> {
    // Building it checks the declaration, the URL and the key variable.
    if let Err(e) = config.provider(name) {
        return Ok((Status::Error, e.to_string()));
    }
    let Some(provider) = config.providers.get(name) else {
        return Ok((
            Status::Error,
            t!("core.config.unknown_provider", name = name),
        ));
    };
    if provider.kind != ProviderKind::ClaudeCode {
        let detail = match &provider.api_key_env {
            Some(var) => t!("doctor.provider.key", var = var),
            None => t!("doctor.provider.no_key"),
        };
        return Ok((Status::Ok, detail));
    }
    let command = provider.command.as_deref().unwrap_or("claude");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(program) = find_program(command, &path) else {
        let detail = t!("doctor.claude.not_found", command = command);
        return Ok((Status::Error, detail));
    };
    crate::block_on(async { Ok(claude_status(&program, global).await) })
}

/// `<command> auth status`. Its output names the account: it is never shown.
async fn claude_status(program: &Path, dir: &Path) -> (Status, String) {
    let command = program.display();
    let mut run = tokio::process::Command::new(program);
    // The same environment as the provider: an API key would answer for the
    // subscription.
    for name in CLAUDE_HIDDEN_ENV {
        run.env_remove(name);
    }
    let run = run
        .args(["auth", "status"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(CLAUDE_TIMEOUT, run).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            let detail = t!("doctor.claude.failed", command = command, error = e);
            return (Status::Error, detail);
        }
        Err(_) => {
            let detail = t!("doctor.claude.timeout", command = command);
            return (Status::Error, detail);
        }
    };
    let reported = serde_json::from_slice::<Value>(&output.stdout)
        .ok()
        .and_then(|v| v.get("loggedIn")?.as_bool());
    // Without that field, the exit status is all there is.
    if output.status.success() && reported != Some(false) {
        (Status::Ok, t!("doctor.claude.ok", command = command))
    } else {
        (Status::Error, t!("doctor.claude.signed_out"))
    }
}

fn check_update(report: &mut Report, config: &UpdateConfig) -> Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let found = crate::block_on(async {
        Ok(tokio::time::timeout(UPDATE_TIMEOUT, update::newer_available(config, current)).await)
    })?;
    let (status, message) = match found {
        Ok(Ok(None)) => (Status::Ok, t!("doctor.update.current")),
        Ok(Ok(Some(offered))) => (
            Status::Warning,
            t!("doctor.update.available", version = offered),
        ),
        Ok(Err(e)) => (
            Status::Warning,
            t!("doctor.update.failed", error = format!("{e:#}")),
        ),
        Err(_) => (Status::Warning, t!("doctor.update.timeout")),
    };
    report.add("update", None, status, message);
    Ok(())
}

/// The files holding secrets or conversations must be private to their owner.
fn check_permissions(report: &mut Report, global: &Path) {
    #[cfg(unix)]
    for (name, exposed) in [
        ("env", Status::Error),
        ("serve.token", Status::Error),
        ("veloce.db", Status::Warning),
    ] {
        use std::os::unix::fs::PermissionsExt as _;

        let path = global.join(name);
        let (status, message) = match path.metadata() {
            Ok(meta) if meta.permissions().mode() & 0o077 != 0 => (
                exposed,
                t!(
                    "doctor.permissions.exposed",
                    path = path.display(),
                    mode = format!("{:o}", meta.permissions().mode() & 0o777)
                ),
            ),
            Ok(_) => (
                Status::Ok,
                t!("doctor.permissions.ok", path = path.display()),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => (
                exposed,
                t!(
                    "doctor.permissions.unreadable",
                    path = path.display(),
                    error = e
                ),
            ),
        };
        report.add("permissions", Some(name), status, message);
    }
}

fn check_service(report: &mut Report) {
    let (status, message) = match service::state() {
        service::State::Running => (Status::Ok, t!("doctor.service.running")),
        service::State::Stopped => (Status::Warning, t!("doctor.service.stopped")),
        // The service is optional.
        service::State::NotInstalled => (Status::Ok, t!("doctor.service.not_installed")),
    };
    report.add("service", None, status, message);
}

/// The web interface: the local server, then the way in from elsewhere.
fn check_web(report: &mut Report, global: &Path, local: &str) -> Result<()> {
    let answer = crate::block_on(async { Ok(web::health(local).await) })?;
    let (status, message) = match answer {
        Ok(_) => (Status::Ok, t!("doctor.web.answering", address = local)),
        Err(error) => {
            let message = t!("doctor.web.silent", address = local, error = error);
            match service::state() {
                service::State::Running => (Status::Error, message),
                service::State::Stopped => (Status::Warning, message),
                // Without the service, nothing is expected to listen.
                service::State::NotInstalled => {
                    (Status::Ok, t!("doctor.web.not_started", address = local))
                }
            }
        }
    };
    report.add("web", None, status, message);

    // A broken config is already reported.
    let Ok(config) = Config::load(global, None) else {
        return Ok(());
    };
    let Some(url) = config.web.public_url.filter(|url| !url.is_empty()) else {
        report.add("public_url", None, Status::Ok, t!("doctor.web.local_only"));
        return Ok(());
    };
    if !url.starts_with("https://") {
        let message = t!("doctor.web.not_https", url = url);
        report.add("public_url", None, Status::Warning, message);
    }
    let answer = crate::block_on(async { Ok(web::health(&url).await) })?;
    let (status, message) = match answer {
        Ok(_) => (Status::Ok, t!("doctor.web.public_ok", url = url)),
        Err(error) => (
            Status::Error,
            t!("doctor.web.public_failed", url = url, error = error),
        ),
    };
    report.add("public_url", None, status, message);
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("veloce-doctor-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, content: &str, mode: u32) {
        std::fs::write(path, content).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_missing_config_is_an_error_that_names_init() {
        let dir = temp("missing");
        let mut report = Report::default();
        check_config(&mut report, &dir, None).unwrap();
        assert_eq!(report.worst(), Status::Error);
        assert!(report.0[0].message.contains("veloce init"));
        assert_eq!(report.json()["checks"][0]["status"], "error");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_signed_in_claude_passes() {
        let dir = temp("claude");
        let program = dir.join("claude");
        for (body, expected) in [
            (
                "echo '{\"loggedIn\": true, \"email\": \"a@b.c\"}'",
                Status::Ok,
            ),
            ("echo '{\"loggedIn\": false}'; exit 1", Status::Error),
            ("exit 1", Status::Error),
        ] {
            write(&program, &format!("#!/bin/sh\n{body}\n"), 0o755);
            let (status, detail) =
                crate::block_on(async { Ok(claude_status(&program, &dir).await) }).unwrap();
            assert_eq!(status, expected, "{body}");
            assert!(!detail.contains("a@b.c"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_public_address_that_does_not_answer_is_an_error() {
        let dir = temp("web");
        let public = "[web]\npublic_url = \"http://127.0.0.1:1\"\n";
        write(&dir.join("config.toml"), public, 0o600);
        let mut report = Report::default();
        check_web(&mut report, &dir, "http://127.0.0.1:1").unwrap();
        let found: Vec<_> = report.0.iter().map(|c| (c.id, c.status)).collect();
        // Not https, then unreachable.
        assert_eq!(found[1], ("public_url", Status::Warning));
        assert_eq!(found[2], ("public_url", Status::Error));

        write(&dir.join("config.toml"), "", 0o600);
        let mut report = Report::default();
        check_web(&mut report, &dir, "http://127.0.0.1:1").unwrap();
        assert_eq!(report.0.len(), 2);
        assert_eq!(report.0[1].status, Status::Ok);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_exposed_secret_is_reported() {
        let dir = temp("permissions");
        write(&dir.join("env"), "", 0o644);
        write(&dir.join("serve.token"), "", 0o600);
        let mut report = Report::default();
        check_permissions(&mut report, &dir);
        let found: Vec<_> = report.0.iter().map(|c| c.status).collect();
        assert_eq!(found, [Status::Error, Status::Ok]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::*;

    fn lines(report: &Report) -> Vec<(Status, String, String)> {
        report
            .0
            .iter()
            .filter(|c| c.id == "mcp")
            .map(|c| {
                (
                    c.status,
                    c.target.clone().unwrap_or_default(),
                    c.message.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn each_mcp_server_has_a_line_and_nothing_is_started() {
        let home = std::env::temp_dir().join(format!("veloce-doctor-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bots")).unwrap();
        // A program that would leave a trace if it were run.
        let trace = home.join("was-run");
        let program = home.join("fake-server");
        std::fs::write(&program, format!("#!/bin/sh\ntouch {}\n", trace.display())).unwrap();
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let text = format!(
            "[providers.mock]\nkind = \"mock\"\n\
             [mcp.ok]\ncommand = \"{}\"\nenv_from = [\"DOCTOR_MCP_PRESENT\"]\n\
             [mcp.lost]\ncommand = \"/nonexistent/server\"\nenv_from = [\"DOCTOR_MCP_ABSENT\"]\n\
             [mcp.remote]\nurl = \"http://mcp.example.com/mcp\"\n\
             [mcp.notion]\nurl = \"https://mcp.example.com/mcp\"\nauth = \"oauth\"\n",
            program.display()
        );
        std::fs::write(home.join("config.toml"), text).unwrap();
        std::fs::write(
            home.join("bots/a.toml"),
            "name = \"a\"\nprovider = \"mock\"\nmodel = \"m\"\nmcp = [\"ok\"]\n",
        )
        .unwrap();
        config::set_secret("DOCTOR_MCP_PRESENT", "x");

        let mut report = Report::default();
        check_config(&mut report, &home, None).unwrap();
        let found = lines(&report);
        assert_eq!(found.len(), 4, "{found:?}");
        let line = |name: &str| found.iter().find(|l| l.1 == name).unwrap();
        let (status, _, message) = line("ok");
        assert_eq!(*status, Status::Ok, "{message}");
        assert!(
            message.contains("found") && message.contains("used by a"),
            "{message}"
        );
        let (status, _, message) = line("lost");
        assert_eq!(*status, Status::Warning);
        assert!(message.contains("not found") && message.contains("DOCTOR_MCP_ABSENT"));
        assert!(message.contains("no bot"));
        let (status, _, message) = line("remote");
        assert_eq!(
            *status,
            Status::Error,
            "http beyond this machine is refused"
        );
        assert!(message.contains("localhost"), "{message}");
        let (status, _, message) = line("notion");
        assert_eq!(*status, Status::Warning);
        assert!(
            message.contains("public_url") && message.contains("not signed in"),
            "{message}"
        );
        assert!(!trace.exists(), "doctor must not start a server");
        std::fs::remove_dir_all(home).unwrap();
    }
}
