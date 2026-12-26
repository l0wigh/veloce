//! Downloads a package and puts it in place, or removes it.
//!
//! Each file is checked against its SHA-256 before anything is done with it.
//! A download cut short goes on where it stopped. The folder of the package
//! appears at once, complete, or not at all.

use std::path::{Path, PathBuf};

use anyhow::Result;
use veloce_proto::VoicePackage;

use super::catalog::Package;

/// `~/.veloce/voice`.
pub fn root(global: &Path) -> PathBuf {
    global.join("voice")
}

/// Folder of an installed package.
pub fn folder(root: &Path, id: VoicePackage) -> PathBuf {
    root.join(super::catalog::slug(id))
}

/// Whether this version of the package is installed.
pub fn installed(_root: &Path, _package: &Package) -> bool {
    todo!("lot A")
}

/// Installs a package. `progress`: bytes received, of `package.size()`.
pub async fn install(
    _root: &Path,
    _package: &Package,
    _progress: impl FnMut(u64) + Send,
) -> Result<()> {
    todo!("lot A")
}

/// Removes a package and what was left of its downloads; `false` if there was
/// nothing. The engine must be stopped.
pub fn remove(_root: &Path, _id: VoicePackage) -> Result<bool> {
    todo!("lot A")
}
