//! Cœur de Veloce : configuration et sessions. Aucune interface ici.

pub mod config;
pub mod session;

pub use config::{Config, ConfigError};
pub use session::{Handle, Session};
