//! Copilot mode: an instruction to the bot (`NOTE`), the human directs and the
//! bot does what is asked. As plan mode, with no lock: the tools and the
//! permissions are those of the active profile.

/// Said to the model with each message; never kept in the history.
pub(crate) const NOTE: &str = include_str!("copilot.md").trim_ascii_end();
