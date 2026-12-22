//! Durable tickets: an ask or a subagent that outlives the turn which
//! started it. The registry in the database is the source of truth, reloaded
//! when a server opens it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use veloce_memory::Store;
use veloce_proto::{TaskInfo, TaskState};

/// The durable tickets, kept in the database of a Veloce directory.
pub struct TaskStore {
    store: Arc<Store>,
    /// The tickets running in this server. What cuts them (the
    /// `AbortHandle` of each) arrives with the behavior of the asks.
    running: Mutex<HashMap<i64, ()>>,
}

impl TaskStore {
    /// Opens the registry. Every ticket still `running` belonged to a server
    /// that is gone: it is written `interrupted`, never replayed.
    pub fn open(store: Arc<Store>) -> Result<Self, String> {
        store.interrupt_running_tasks()?;
        Ok(Self {
            store,
            running: Mutex::new(HashMap::new()),
        })
    }

    /// The tickets of a conversation, the oldest first.
    pub fn list(&self, conversation: i64) -> Result<Vec<TaskInfo>, String> {
        self.store.tasks(conversation)
    }

    /// Registers a new ticket, `running`; its number is never reused.
    pub fn insert(
        &self,
        conversation: i64,
        caller: &str,
        target: &str,
        kind: &str,
        input: &str,
    ) -> Result<TaskInfo, String> {
        let info = self
            .store
            .insert_task(conversation, caller, target, kind, input)?;
        lock(&self.running).insert(info.id, ());
        Ok(info)
    }

    /// Changes the state of a ticket, with its result once over.
    pub fn set_state(
        &self,
        id: i64,
        state: TaskState,
        result: Option<String>,
        is_error: Option<bool>,
    ) -> Result<(), String> {
        self.store
            .set_task_state(id, state, result.as_deref(), is_error)?;
        let mut running = lock(&self.running);
        if state == TaskState::Running {
            running.insert(id, ());
        } else {
            running.remove(&id);
        }
        Ok(())
    }
}

/// A poisoned lock still holds usable data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
