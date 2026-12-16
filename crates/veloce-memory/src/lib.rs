//! Mémoire des bots et archive des conversations.
//!
//! `MemoryStore` est la partie branchable (Otcho, Mnemosyne, MCP…). L'archive
//! reste locale : rien n'en est supprimé, d'où une compaction sans perte.

mod admin;
mod sqlite;

pub use admin::Dump;

pub use sqlite::{Lock, Saved, SkillVersion, Store, chat_key};

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub id: i64,
    pub scope: String,
    pub text: String,
    /// Injecté dans le prompt système.
    pub pinned: bool,
}

pub type Result<T> = std::result::Result<T, String>;

pub trait MemoryStore: Send + Sync {
    fn put(&self, scope: &str, text: &str, pinned: bool) -> Result<i64>;
    /// Les `k` souvenirs les plus proches de `query` dans ces portées.
    fn search(&self, query: &str, scopes: &[String], k: usize) -> Result<Vec<Memory>>;
    fn get(&self, id: i64) -> Result<Option<Memory>>;
    /// `false` si le souvenir n'est pas dans ces portées.
    fn forget(&self, id: i64, scopes: &[String]) -> Result<bool>;
    /// Du plus récent au plus ancien.
    fn list(&self, scopes: &[String]) -> Result<Vec<Memory>>;
}
