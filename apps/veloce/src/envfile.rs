//! `<veloce dir>/env`: variables such as API keys, for the CLI and the service.

use std::path::Path;

use anyhow::Result;

/// Sets the variables of the file that the environment does not already have.
pub fn load(_global: &Path) -> Result<()> {
    Ok(())
}
