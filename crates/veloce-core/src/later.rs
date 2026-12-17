//! Calling on another bot, during its call or in the background.
//!
//! What runs in the background belongs to the turn that asked: it is polled
//! along with the turn and dropped with it, never spawned. Stopping a turn so
//! stops all of it at once, and frees the memory of the bots called on.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::StreamExt;
use futures::future::{BoxFuture, FutureExt, Shared};
use futures::stream::FuturesUnordered;
use tokio::sync::{mpsc, oneshot};
use veloce_memory::Store;
use veloce_proto::{ContentPart, Event};

use crate::agent::{Agent, Desk, Tally, add_usage};

/// Over once a call to a bot, and those made to it before, are over.
type Over = Shared<BoxFuture<'static, ()>>;

/// The rank of a call among those made to one bot: two at once would not share
/// its memory. Freed when dropped.
pub(crate) struct Place {
    before: Option<Over>,
    _released: oneshot::Sender<()>,
}

type Task = BoxFuture<'static, ()>;

/// The asks of one turn.
pub(crate) struct Asks {
    launch: Option<mpsc::UnboundedSender<Task>>,
    answers: (
        mpsc::UnboundedSender<ContentPart>,
        mpsc::UnboundedReceiver<ContentPart>,
    ),
    /// Answers received, not yet in the history.
    pub ready: VecDeque<ContentPart>,
    sent: AtomicU32,
    pub delivered: u32,
    /// Asks launched whose answer has not come: ticket, call, bot.
    open: Mutex<Vec<(u32, String, String)>>,
    /// The last call made to each bot.
    last: Mutex<HashMap<String, Over>>,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            launch: None,
            answers: mpsc::unbounded_channel(),
            ready: VecDeque::new(),
            sent: AtomicU32::new(0),
            delivered: 0,
            open: Mutex::default(),
            last: Mutex::default(),
        }
    }
}

impl Asks {
    /// Taken in the order the model made the calls, before any of them runs.
    pub fn place(&self, bot: &str) -> Place {
        let (released, over) = oneshot::channel::<()>();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let before = last.get(bot).cloned();
        let earlier = before.clone();
        let mine = async move {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            // Never sent: dropping the place is what frees it.
            let _ = over.await;
        };
        last.insert(bot.to_owned(), mine.boxed().shared());
        Place {
            before,
            _released: released,
        }
    }

    /// Gives what runs the background asks of a turn: poll it with the turn.
    pub fn start(&mut self) -> impl Future<Output = Infallible> + Send + use<> {
        let (launch, launched) = mpsc::unbounded_channel();
        self.launch = Some(launch);
        run(launched)
    }

    /// The number of a new background ask.
    pub fn ticket(&self) -> u32 {
        self.sent.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Whether some answers are still to be given to the model.
    pub fn unanswered(&self) -> bool {
        self.sent.load(Ordering::Relaxed) > self.delivered
    }

    /// Runs `consultation` in the background: its outcome becomes the answer to
    /// `ticket`.
    pub fn launch(
        &self,
        consultation: BoxFuture<'static, Result<String, String>>,
        call_id: String,
        ticket: u32,
        bot: String,
    ) -> Result<(), String> {
        let answers = self.answers.0.clone();
        let asked = (ticket, call_id.clone(), bot.clone());
        let task = async move {
            let outcome = consultation.await;
            let is_error = outcome.is_err();
            // The turn may be over: then nobody reads it.
            let _ = answers.send(ContentPart::Answer {
                call_id,
                ticket,
                bot,
                content: veloce_tools::truncate(outcome.unwrap_or_else(|e| e)),
                is_error,
            });
        };
        let launch = self.launch.as_ref().ok_or("ask is not available")?;
        let _ = launch.send(task.boxed());
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.push(asked);
        Ok(())
    }

    /// Takes the answers that have come.
    pub fn collect(&mut self) {
        while let Ok(answer) = self.answers.1.try_recv() {
            self.receive(answer);
        }
    }

    fn receive(&mut self, answer: ContentPart) {
        if let ContentPart::Answer { ticket, .. } = &answer {
            let open = self.open.get_mut().unwrap_or_else(PoisonError::into_inner);
            open.retain(|(t, ..)| t != ticket);
        }
        self.ready.push_back(answer);
    }

    /// The turn is over: the answers not given to the model yet, in ticket
    /// order. A bot still at work gets one saying it was stopped, so that no
    /// ticket waits forever.
    pub fn close(&mut self) -> Vec<ContentPart> {
        self.collect();
        let open = self.open.get_mut().unwrap_or_else(PoisonError::into_inner);
        let stopped = open
            .drain(..)
            .map(|(ticket, call_id, bot)| ContentPart::Answer {
                call_id,
                ticket,
                bot,
                content: "stopped before answering".into(),
                is_error: true,
            });
        let mut late: Vec<ContentPart> = self.ready.drain(..).chain(stopped).collect();
        late.sort_by_key(|part| match part {
            ContentPart::Answer { ticket, .. } => *ticket,
            _ => 0,
        });
        late
    }

    /// Waits for the next answer. Cancel safe.
    pub async fn next(&mut self) {
        if let Some(answer) = self.answers.1.recv().await {
            self.receive(answer);
        }
    }
}

async fn run(mut launched: mpsc::UnboundedReceiver<Task>) -> Infallible {
    let mut running = FuturesUnordered::new();
    loop {
        tokio::select! {
            Some(task) = launched.recv() => running.push(task),
            Some(()) = running.next() => {}
            else => std::future::pending::<()>().await,
        }
    }
}

/// A bot called on. What it spent counts for the asking turn, even if it is
/// stopped before its end.
struct Consulted {
    agent: Agent,
    asking: Arc<Mutex<Tally>>,
}

impl Drop for Consulted {
    fn drop(&mut self) {
        let spent = self.agent.tally().spent;
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        asking.spent.add(spent);
    }
}

/// One call to a bot, ready to run. It owns all it needs.
pub(crate) struct Consultation {
    pub agent: Agent,
    /// Where the bot keeps what it was asked in this conversation.
    pub memory: Option<(Arc<Store>, String)>,
    pub input: String,
    pub id: u64,
    pub call_id: String,
    pub bot: String,
    pub events: mpsc::Sender<Event>,
    pub desk: Desk,
    pub asking: Arc<Mutex<Tally>>,
    pub place: Option<Place>,
}

impl Consultation {
    /// What the bot does is shown to the interface, and its permission requests
    /// reach the human. `BoxFuture`: recursive.
    pub fn run(self) -> BoxFuture<'static, Result<String, String>> {
        async move {
            let Consultation {
                agent,
                memory,
                input,
                id,
                call_id,
                bot,
                events,
                desk,
                asking,
                mut place,
            } = self;
            if let Some(before) = place.as_mut().and_then(|p| p.before.take()) {
                before.await;
            }
            // Declared after `place`: its memory is free before its rank is.
            let mut other = Consulted { agent, asking };
            // It remembers the earlier requests of this conversation.
            if let Some((store, key)) = memory {
                // Already open higher up in the chain: it starts from scratch.
                let _ = other.agent.attach(store, key);
            }
            other.agent.begin(input, &[]);

            let (sender, mut receiver) = mpsc::channel::<Event>(64);
            let wrap = |event| Event::Delegated {
                id,
                call_id: Some(call_id.clone()),
                bot: bot.clone(),
                event: Box::new(event),
            };
            let end = {
                let turn = other.agent.respond(id, &sender, desk, None);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        biased;
                        Some(event) = receiver.recv() => {
                            let _ = events.send(wrap(event)).await;
                        }
                        end = &mut turn => break end,
                    }
                }
            };
            while let Ok(event) = receiver.try_recv() {
                let _ = events.send(wrap(event)).await;
            }
            let outcome = other.agent.finish();
            for event in outcome.answered {
                let _ = events.send(wrap(event)).await;
            }
            let _ = events.send(wrap(end.clone())).await;
            match end {
                Event::MessageEnd { usage, .. } => {
                    let mut asking = other.asking.lock().unwrap_or_else(PoisonError::into_inner);
                    add_usage(&mut asking.delegated, usage);
                    Ok(outcome.text)
                }
                Event::Error { message } => Err(message),
                _ => Err("no answer".into()),
            }
        }
        .boxed()
    }
}
