//! Memory of the bots and archive of the conversations.
//!
//! `MemoryStore` is the pluggable part (Otcho, Mnemosyne, MCP…). The archive
//! stays local: nothing is removed from it, hence a lossless compaction.

mod admin;
mod devices;
mod sqlite;
mod usage;

pub use admin::{Dump, DumpFile};
pub use devices::{NewPairing, PairError};

pub use sqlite::{ALREADY_OPEN, Lock, Saved, SkillVersion, Store, chat_key, line_key, split_line};
pub use usage::{Today, UsageFilter, UsageGroup, UsageKey, UsageRow, UsageTotal, summarize};

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub id: i64,
    pub scope: String,
    pub text: String,
    /// Injected into the system prompt.
    pub pinned: bool,
}

pub type Result<T> = std::result::Result<T, String>;

pub trait MemoryStore: Send + Sync {
    fn put(&self, scope: &str, text: &str, pinned: bool) -> Result<i64>;
    /// The `k` memories closest to `query` in these scopes.
    fn search(&self, query: &str, scopes: &[String], k: usize) -> Result<Vec<Memory>>;
    fn get(&self, id: i64) -> Result<Option<Memory>>;
    /// `false` if the memory is not in these scopes.
    fn forget(&self, id: i64, scopes: &[String]) -> Result<bool>;
    /// From the most recent to the oldest.
    fn list(&self, scopes: &[String]) -> Result<Vec<Memory>>;
}
