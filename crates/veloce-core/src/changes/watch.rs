//! A call being followed: listed before, compared after, and what it changed
//! told to the interfaces. The listing runs apart from the async threads.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::mpsc;
use veloce_proto::Event;
use veloce_tools::Context;

use super::{Before, Changes, Tracker, tracker};

/// Where what a call changed is told.
#[derive(Clone)]
struct Told {
    events: mpsc::Sender<Event>,
    id: u64,
    call_id: String,
}

impl Told {
    fn event(&self, changes: Changes) -> Event {
        Event::FilesChanged {
            id: self.id,
            call_id: self.call_id.clone(),
            shared: changes.shared,
            more: changes.more,
            files: changes.files,
        }
    }
}

struct Call {
    tracker: Arc<Tracker>,
    number: u64,
    done: bool,
}

impl Drop for Call {
    fn drop(&mut self) {
        if !self.done {
            self.tracker.forget(self.number);
        }
    }
}

/// A call that may write anywhere in the folder. Dropped before [`Self::finish`]
/// (the command was stopped), it still tells what changed: drop it after what
/// it follows.
pub(crate) struct Watch {
    call: Option<Call>,
    told: Told,
}

impl Watch {
    pub(crate) async fn start(
        context: &Context,
        events: &mpsc::Sender<Event>,
        id: u64,
        call_id: &str,
    ) -> Self {
        let told = Told {
            events: events.clone(),
            id,
            call_id: call_id.to_owned(),
        };
        if context.workspace.as_os_str().is_empty() {
            return Self { call: None, told };
        }
        let (private, root) = (context.private.clone(), context.workspace.clone());
        // Given up meanwhile, the `Call` is dropped with the result.
        let call = tokio::task::spawn_blocking(move || {
            let tracker = tracker(&private, &root);
            let number = tracker.begin()?;
            Some(Call {
                tracker,
                number,
                done: false,
            })
        })
        .await
        .ok()
        .flatten();
        Self { call, told }
    }

    pub(crate) async fn finish(mut self) {
        let Some(mut call) = self.call.take() else {
            return;
        };
        let found = tokio::task::spawn_blocking(move || {
            call.done = true;
            call.tracker.end(call.number)
        })
        .await;
        if let Ok(Some(changes)) = found
            && !(changes.files.is_empty() && changes.more == 0)
        {
            let _ = self.told.events.send(self.told.event(changes)).await;
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let Some(mut call) = self.call.take() else {
            return;
        };
        call.done = true;
        // Here and now, so that it is told before the end of the turn.
        let Some(changes) = call.tracker.end(call.number) else {
            return;
        };
        if changes.files.is_empty() && changes.more == 0 {
            return;
        }
        let event = self.told.event(changes);
        if let Err(mpsc::error::TrySendError::Full(event)) = self.told.events.try_send(event)
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let events = self.told.events.clone();
            runtime.spawn(async move { events.send(event).await });
        }
    }
}

/// The one file `write` or `edit` is about to write. It always says what it
/// wrote, even nothing: the arguments of the call are then not counted.
pub(crate) struct FileWatch {
    file: Option<Writing>,
    told: Told,
}

/// A file marked as being written, until dropped.
struct Writing {
    tracker: Arc<Tracker>,
    name: String,
    before: Option<Before>,
    done: bool,
}

impl Drop for Writing {
    fn drop(&mut self) {
        if !self.done {
            self.tracker.end_file(&self.name, None);
        }
    }
}

impl FileWatch {
    /// `path` is the resolved target of the call.
    pub(crate) async fn start(
        context: &Context,
        path: &Path,
        events: &mpsc::Sender<Event>,
        id: u64,
        call_id: &str,
    ) -> Self {
        let told = Told {
            events: events.clone(),
            id,
            call_id: call_id.to_owned(),
        };
        let (private, root) = (context.private.clone(), context.workspace.clone());
        let path = path.to_owned();
        // Given up meanwhile, the `Writing` is dropped with the result.
        let file = tokio::task::spawn_blocking(move || {
            let tracker = tracker(&private, &root);
            let name = tracker.name(&path)?;
            let before = Some(tracker.begin_file(&name));
            Some(Writing {
                tracker,
                name,
                before,
                done: false,
            })
        })
        .await
        .ok()
        .flatten();
        Self { file, told }
    }

    /// `written`: the tool succeeded.
    pub(crate) async fn finish(mut self, written: bool) {
        let Some(mut file) = self.file.take() else {
            return;
        };
        let found = tokio::task::spawn_blocking(move || {
            file.done = true;
            let before = file.before.take().filter(|_| written);
            file.tracker.end_file(&file.name, before)
        })
        .await;
        if let Ok(Some(changes)) = found {
            let _ = self.told.events.send(self.told.event(changes)).await;
        }
    }
}
