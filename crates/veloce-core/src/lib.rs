//! Veloce core: configuration, bots, sessions and rooms. No interface here.

pub mod agent;
pub mod attachments;
pub mod config;
mod context;
pub mod data;
pub mod docs;
pub mod goal;
pub mod hub;
pub mod images;
mod journal;
mod judge;
mod later;
pub mod limits;
mod mcp;
pub mod mcp_config;
mod plan;
mod plan_file;
mod pricing;
mod pulse;
pub mod questions;
pub mod room;
pub mod session;
pub mod skills;
mod strip;
mod tasks;
pub mod team;

pub use agent::Agent;
pub use attachments::Attachments;
pub use config::{Config, ConfigError, RoomMode, RoomSpec};
pub use room::Room;
pub use session::{Handle, Session};
pub use skills::Skills;
pub use tasks::TaskStore;
pub use team::{ProviderFactory, Team};
pub use veloce_memory::{Memory, MemoryStore, Store};
