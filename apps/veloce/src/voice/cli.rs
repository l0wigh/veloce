//! `veloce voice status`, `veloce voice install <package>` and
//! `veloce voice remove <package>`.

use std::path::Path;

use anyhow::Result;
use veloce_core::config::VoiceConfig;

/// What `veloce voice status` prints: for each side, who listens or speaks;
/// for each package, its slug, its name, its size and whether it is installed.
pub fn describe(_root: &Path, _voice: &VoiceConfig, _supported: bool) -> String {
    todo!("lot F")
}

/// `45 MB`, in millions of bytes, rounded, at least 1.
pub fn megabytes(_bytes: u64) -> u64 {
    todo!("lot F")
}

pub fn status() -> Result<()> {
    todo!("lot F")
}

/// `package`: `whisper` or `pocket`.
pub fn install(_package: &str) -> Result<()> {
    todo!("lot F")
}

pub fn remove(_package: &str) -> Result<()> {
    todo!("lot F")
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
