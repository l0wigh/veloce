//! Cœur de Veloce : configuration, bots, sessions et salons. Aucune interface ici.

pub mod agent;
pub mod config;
mod context;
pub mod data;
mod docs;
pub mod hub;
mod judge;
pub mod room;
pub mod session;
pub mod skills;
pub mod team;

pub use agent::Agent;
pub use config::{Config, ConfigError, RoomMode, RoomSpec};
pub use room::Room;
pub use session::{Handle, Session};
pub use skills::Skills;
pub use team::{ProviderFactory, Team};
pub use veloce_memory::{Memory, MemoryStore, Store};
