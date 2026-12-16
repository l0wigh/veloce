//! `veloce serve` as a systemd user service.

use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NotInstalled,
    Stopped,
    Running,
}

pub fn state() -> State {
    State::NotInstalled
}

pub fn install() -> Result<()> {
    bail!("not implemented")
}

pub fn uninstall() -> Result<()> {
    bail!("not implemented")
}

pub fn status() -> Result<()> {
    bail!("not implemented")
}

/// Restarts the service if it is running, after an update.
pub fn restart_if_running() -> Result<()> {
    Ok(())
}
