//! `[voice]` of the global `config.toml`, read by `veloce-core`, written here.

use std::path::Path;

use anyhow::Result;
use veloce_core::config::VoiceConfig;

/// Writes `[voice]` in a config file, keeping the rest of it, comments included.
pub fn save(_path: &Path, _voice: &VoiceConfig) -> Result<()> {
    todo!("lot A")
}
