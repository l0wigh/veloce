//! `veloce voice status`, `veloce voice install <package>` and
//! `veloce voice remove <package>`.

use std::io::{IsTerminal as _, Write as _};
use std::path::Path;

use anyhow::{Context as _, Result};
use veloce_core::config::VoiceConfig;
use veloce_core::{Config, config};
use veloce_i18n::t;
use veloce_proto::{VoiceEngine, VoiceSide};

use super::catalog;
use super::install as packages;

/// What `veloce voice status` prints: for each side, who listens or speaks;
/// for each package, its slug, its name, its size and whether it is installed.
pub fn describe(root: &Path, voice: &VoiceConfig, supported: bool) -> String {
    let mut lines = vec![
        format!("{}: {}", t!("voice.status_input"), side(&voice.input)),
        format!("{}: {}", t!("voice.status_output"), side(&voice.output)),
    ];
    if !supported {
        lines.push(t!("voice.unsupported"));
    }
    for id in catalog::ALL {
        let package = catalog::package(id);
        let folder = packages::folder(root, id);
        // Only look inside a folder that exists: nothing is created, and an
        // installation not finished yet shows as absent.
        let state = if folder.exists() && packages::installed(root, &package) {
            t!("voice.installed")
        } else {
            t!("voice.absent")
        };
        lines.push(format!(
            "{}\t{}  {} MB  {}",
            catalog::slug(id),
            catalog::name(id),
            megabytes(package.size()),
            state
        ));
    }
    lines.join("\n")
}

/// One side of the voice, as `engine` then its settings.
fn side(side: &VoiceSide) -> String {
    let engine = match side.engine {
        VoiceEngine::Local => "local",
        VoiceEngine::Openai => "openai",
        VoiceEngine::Browser => "browser",
    };
    let mut parts = vec![engine.to_owned()];
    let fields = [
        (t!("voice.status_language"), &side.language),
        (t!("voice.status_voice"), &side.voice),
        (t!("voice.status_url"), &side.url),
        (t!("voice.status_model"), &side.model),
        (t!("voice.status_key_env"), &side.api_key_env),
    ];
    for (label, value) in fields {
        if let Some(value) = value {
            parts.push(format!("{label}={value}"));
        }
    }
    parts.join(" ")
}

/// `45 MB`, in millions of bytes, rounded, at least 1.
pub fn megabytes(bytes: u64) -> u64 {
    (bytes.saturating_add(500_000) / 1_000_000).max(1)
}

pub fn status() -> Result<()> {
    let global = global()?;
    let config = Config::load(&global, None)?;
    let root = packages::root(&global);
    println!("{}", describe(&root, &config.voice, catalog::supported()));
    Ok(())
}

/// `package`: `whisper` or `pocket`.
pub fn install(package: &str) -> Result<()> {
    let id = package_id(package)?;
    anyhow::ensure!(catalog::supported(), t!("voice.unsupported"));
    let global = global()?;
    let root = packages::root(&global);
    let item = catalog::package(id);
    let name = catalog::name(id);
    let total = megabytes(item.size());
    let terminal = std::io::stdout().is_terminal();
    let result = crate::block_on(packages::install(&root, &item, |received| {
        if terminal {
            let line = t!(
                "voice.installing",
                name = name,
                received = megabytes(received),
                size = total
            );
            print!("\r{line}\x1b[K");
            let _ = std::io::stdout().flush();
        }
    }));
    if terminal {
        print!("\r\x1b[K");
        let _ = std::io::stdout().flush();
    }
    result?;
    println!("{}", t!("voice.install_done", name = name));
    Ok(())
}

pub fn remove(package: &str) -> Result<()> {
    let id = package_id(package)?;
    let global = global()?;
    let root = packages::root(&global);
    let name = catalog::name(id);
    anyhow::ensure!(
        packages::folder(&root, id).exists(),
        t!("voice.not_installed", name = name)
    );
    if packages::remove(&root, id)? {
        println!("{}", t!("voice.remove_done", name = name));
    } else {
        println!("{}", t!("voice.not_installed", name = name));
    }
    Ok(())
}

fn package_id(package: &str) -> Result<veloce_proto::VoicePackage> {
    catalog::from_slug(package).ok_or_else(|| {
        let known: Vec<&str> = catalog::ALL.into_iter().map(catalog::slug).collect();
        anyhow::anyhow!(t!(
            "voice.unknown_package",
            name = package,
            known = known.join(", ")
        ))
    })
}

fn global() -> Result<std::path::PathBuf> {
    config::global_dir().context(t!("app.no_home"))
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
