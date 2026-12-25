//! Goal mode: the human gives the bot an objective, and the server starts a
//! new turn each time one ends, until the bot reports (`goal_done`) or a stop
//! is reached. The loop is in the session (`Session::run`), which asks
//! [`settle`] what to do when a turn is over; the hub only starts, stops,
//! resumes and closes.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::json;
use veloce_memory::Store;
use veloce_proto::{Event, GoalPhase, GoalReason, GoalState, Nudge, ToolDef};

use crate::goal_check::{Check, Outcome};

pub(crate) const DONE: &str = "goal_done";

/// Turns when the human sets none.
pub const DEFAULT_TURNS: u32 = 20;
pub const MAX_TURNS: u32 = 200;
/// Working time, in minutes.
pub const MIN_MINUTES: u32 = 5;
pub const MAX_MINUTES: u32 = 24 * 60;
/// Characters.
pub const MAX_OBJECTIVE: usize = 4000;
pub const MAX_REPORT: usize = 20_000;
/// Errors in a row that stop the goal.
const MAX_ERRORS: u32 = 3;
/// Reports the reviewer may refuse in a turn: the next one is for the human.
pub(crate) const MAX_REFUSALS: u32 = 2;
/// Working time given to a goal that starts again with none left, in minutes.
const MORE_MINUTES: u32 = 60;
/// Turns in a row without a tool call that stop the goal.
const MAX_IDLE: u32 = 2;

/// Where the goal of the conversation is kept. Only the bot of a conversation
/// has one: the bots it calls on and its copies do not.
#[derive(Clone)]
pub(crate) struct Slot {
    store: Arc<Store>,
    conversation: i64,
}

impl Slot {
    pub fn new(store: Arc<Store>, conversation: i64) -> Self {
        Self {
            store,
            conversation,
        }
    }

    /// Read again each time: the human changes it from outside the turn.
    pub fn get(&self) -> Option<GoalState> {
        self.store.goal_state(self.conversation).ok().flatten()
    }

    pub fn change(
        &self,
        change: impl FnOnce(Option<GoalState>) -> Result<Option<GoalState>, String>,
    ) -> Result<Option<GoalState>, String> {
        self.store.change_goal_state(self.conversation, change)
    }

    /// Whether a goal runs: the tool `goal_done` is offered then.
    pub fn running(&self) -> Option<GoalState> {
        self.get().filter(|g| g.phase == GoalPhase::Running)
    }
}

/// What the goal has spent, shared by the bot of the conversation, the bots it
/// calls on and its copies: the cap covers all of their branches, and is
/// checked before each model call, like the other limits.
#[derive(Default)]
pub(crate) struct Meter {
    cap: Option<u64>,
    spent: AtomicU64,
    priced: AtomicU32,
    unpriced: AtomicU32,
    /// The cap stopped a call: the turn ended on that.
    tripped: AtomicBool,
}

fn dollars(microusd: u64) -> String {
    format!("{:.4}", microusd as f64 / 1e6)
}

impl Meter {
    /// Starts from what the goal has spent so far.
    pub fn of(goal: &GoalState) -> Self {
        Self {
            cap: goal.cap_microusd,
            spent: AtomicU64::new(goal.spent_microusd),
            priced: AtomicU32::new(goal.priced_calls),
            unpriced: AtomicU32::new(goal.unpriced_calls),
            tripped: AtomicBool::new(false),
        }
    }

    /// A model call was made; `None` if its price is not known (a
    /// subscription has none).
    pub fn charge(&self, cost: Option<i64>) {
        match cost {
            Some(cost) => {
                self.spent
                    .fetch_add(u64::try_from(cost).unwrap_or(0), Ordering::Relaxed);
                self.priced.fetch_add(1, Ordering::Relaxed);
            }
            None => {
                self.unpriced.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn write(&self, goal: &mut GoalState) {
        goal.spent_microusd = self.spent.load(Ordering::Relaxed);
        goal.priced_calls = self.priced.load(Ordering::Relaxed);
        goal.unpriced_calls = self.unpriced.load(Ordering::Relaxed);
        goal.cost_partial = goal.priced_calls > 0 && goal.unpriced_calls > 0;
    }

    /// Why no model call may start: the cap is reached.
    pub fn reached(&self) -> Option<String> {
        let cap = self.cap?;
        let spent = self.spent.load(Ordering::Relaxed);
        if spent < cap {
            return None;
        }
        self.tripped.store(true, Ordering::SeqCst);
        Some(veloce_i18n::t!(
            "core.goal.cap",
            spent = dollars(spent),
            limit = dollars(cap)
        ))
    }

    pub fn tripped(&self) -> bool {
        self.tripped.load(Ordering::SeqCst)
    }
}

/// What a turn did that decides what follows it.
#[derive(Default)]
pub(crate) struct Facts {
    /// The report of `goal_done`.
    pub report: Option<String>,
    /// `ask_user` was called: the human is to answer.
    pub asked: bool,
    /// Tool calls made.
    pub calls: u32,
    /// The subscription's quota stopped a model call.
    pub subscription: bool,
    /// What the reviewer said last; none if it was not asked or did not answer.
    pub check: Option<Check>,
    /// Reports it refused.
    pub refusals: u32,
}

impl Facts {
    pub fn lock(facts: &Mutex<Self>) -> std::sync::MutexGuard<'_, Self> {
        facts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `goal_done`, offered while a goal runs.
pub(crate) fn done_def() -> ToolDef {
    ToolDef {
        name: DONE.into(),
        description: "Report that the goal is reached: what was done, how it was checked, what \
                      remains. The user confirms or asks for more. Your turn ends here."
            .into(),
        schema: json!({"type": "object", "properties": {
            "report": {"type": "string", "description": "the report, in Markdown (20000 characters at most)"},
        }, "required": ["report"]}),
    }
}

/// Said to the model with a message of the human while a goal runs; never kept
/// in the history. A turn that starts with a nudge needs no such thing.
pub(crate) fn note(goal: &GoalState) -> String {
    format!(
        "A goal is in progress: keep working toward it, turn after turn, without waiting for \
         the user. When it is done, call `{}` with a report. If a decision is the user's, call \
         `ask_user`.",
        end_tool(goal)
    )
}

/// The tool that reports the end: `plan_done` for a goal started from a plan,
/// which closes both with one report.
fn end_tool(goal: &GoalState) -> &'static str {
    if goal.from_plan { "plan_done" } else { DONE }
}

/// The goal has no money left: no model call can start.
pub(crate) fn cap_reached(goal: &GoalState) -> bool {
    goal.cap_microusd
        .is_some_and(|cap| goal.spent_microusd >= cap)
}

/// The goal is back under way, with more turns or time if none is left.
pub(crate) fn run_again(goal: &mut GoalState) {
    goal.phase = GoalPhase::Running;
    goal.reason = None;
    goal.waiting = false;
    (goal.errors, goal.idle_turns) = (0, 0);
    if goal.turn >= goal.max_turns {
        goal.max_turns = goal.turn + DEFAULT_TURNS;
    }
    if remaining(goal).is_some_and(|left| left.is_zero()) {
        let used = u32::try_from(goal.elapsed_ms.div_ceil(60_000)).unwrap_or(u32::MAX);
        goal.max_minutes = Some(used.saturating_add(MORE_MINUTES));
    }
}

/// Paused until the human says something. Not once its cap is reached, where
/// no model call could start.
pub(crate) fn held(goal: &GoalState) -> bool {
    goal.phase == GoalPhase::Paused
        && goal.reason == Some(GoalReason::Waiting)
        && !cap_reached(goal)
}

/// A message of the human is about to be read. The hub has already set the
/// goal back under way, unless the reviewer paused it since the message left.
pub(crate) fn heard(slot: &Slot) {
    if slot.get().as_ref().is_some_and(held) {
        let _ = slot.change(|current| {
            Ok(current.map(|mut g| {
                if held(&g) {
                    run_again(&mut g);
                }
                g
            }))
        });
    }
}

/// The line that starts the turn after `goal.turn`; `missing`: what the
/// reviewer found missing.
pub(crate) fn nudge(goal: &GoalState, missing: Option<&str>) -> Nudge {
    let turn = goal.turn + 1;
    let spent = goal.cap_microusd.map(|_| goal.spent_microusd);
    let minutes = |ms: u64| u32::try_from(ms / 60_000).unwrap_or(u32::MAX);
    let elapsed = goal.max_minutes.map(|_| minutes(goal.elapsed_ms));
    let mut text = format!(
        "Keep working toward the goal: {}. Turn {turn} of {}",
        goal.objective.trim_end_matches('.'),
        goal.max_turns
    );
    if let (Some(spent), Some(cap)) = (spent, goal.cap_microusd) {
        text.push_str(&format!(
            ", ${:.2} of ${:.2} spent",
            spent as f64 / 1e6,
            cap as f64 / 1e6
        ));
    }
    if let (Some(elapsed), Some(max)) = (elapsed, goal.max_minutes) {
        text.push_str(&format!(", {elapsed} of {max} minutes used"));
    }
    text.push('.');
    if let Some(missing) = missing {
        text.push_str(&format!(
            " A reviewer says what is missing: {}.",
            missing.trim_end_matches('.')
        ));
    }
    text.push_str(&format!(
        " When it is done, call `{}` with a report. If a decision is the user's, call \
         `ask_user`.",
        end_tool(goal)
    ));
    Nudge {
        turn,
        max_turns: goal.max_turns,
        spent_microusd: spent,
        cap_microusd: goal.cap_microusd,
        elapsed_minutes: elapsed,
        max_minutes: goal.max_minutes,
        reason: missing.map(str::to_owned),
        text,
    }
}

/// A turn begins: if a goal runs, it counts it. The state to work under.
pub(crate) fn begin(slot: &Slot) -> Option<GoalState> {
    slot.change(|current| {
        Ok(current.map(|mut g| {
            if g.phase == GoalPhase::Running {
                g.turn += 1;
                g.waiting = false;
            }
            g
        }))
    })
    .ok()
    .flatten()
    .filter(|g| g.phase == GoalPhase::Running)
}

/// Time left for a turn of the goal; `None` without a time limit.
pub(crate) fn remaining(goal: &GoalState) -> Option<Duration> {
    let max = u64::from(goal.max_minutes?) * 60_000;
    Some(Duration::from_millis(max.saturating_sub(goal.elapsed_ms)))
}

/// What follows a turn.
pub(crate) struct Settled {
    /// The state after it, if there is a goal.
    pub goal: Option<GoalState>,
    /// The line of the next turn, if the loop goes on.
    pub nudge: Option<Nudge>,
    /// The loop goes on once background work of the bot has answered.
    pub waiting: bool,
}

fn stop(goal: &mut GoalState, reason: GoalReason) {
    goal.phase = GoalPhase::Stopped;
    goal.reason = Some(reason);
}

/// A turn of the goal is over: counts what it spent and took, then decides.
/// `timed_out`: the time of the goal ran out during the turn, which was cut.
/// `busy`: background work of the bot is still to answer.
pub(crate) fn settle(
    slot: &Slot,
    meter: &Meter,
    took: Duration,
    end: &Event,
    facts: &Facts,
    timed_out: bool,
    busy: bool,
) -> Settled {
    let mut next = false;
    let kept = slot.change(|current| {
        let Some(mut goal) = current else {
            return Ok(None);
        };
        meter.write(&mut goal);
        goal.elapsed_ms += u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        if goal.phase == GoalPhase::Running {
            next = decide(&mut goal, meter, end, facts, timed_out, busy);
        }
        Ok(Some(goal))
    });
    let Ok(Some(goal)) = kept else {
        return Settled {
            goal: None,
            nudge: None,
            waiting: false,
        };
    };
    Settled {
        nudge: next.then(|| {
            let missing = facts.check.as_ref();
            let missing = missing.filter(|c| c.outcome == Outcome::Continue);
            nudge(&goal, missing.map(|c| c.reason.as_str()))
        }),
        waiting: goal.phase == GoalPhase::Running && goal.waiting,
        goal: Some(goal),
    }
}

/// Changes the phase if the turn ends the goal or pauses it; `true` if the
/// loop goes on with a new turn. `false` with the phase still running: the
/// human is to answer first, or background work if `goal.waiting` is set.
fn decide(
    goal: &mut GoalState,
    meter: &Meter,
    end: &Event,
    facts: &Facts,
    timed_out: bool,
    busy: bool,
) -> bool {
    let said = facts.check.as_ref().map(|c| c.reason.clone());
    let said = said.filter(|reason| !reason.is_empty());
    if let Some(report) = &facts.report {
        (goal.errors, goal.idle_turns) = (0, 0);
        goal.phase = GoalPhase::Reported;
        goal.reason = None;
        goal.report = Some(report.clone());
        goal.note = said;
        return false;
    }
    let (mut wait, mut held) = (false, false);
    match end {
        Event::Cancelled { .. } => {
            stop(
                goal,
                if timed_out {
                    GoalReason::Time
                } else {
                    GoalReason::Stop
                },
            );
            return false;
        }
        Event::Error { .. } if meter.tripped() => {
            stop(goal, GoalReason::Cap);
            return false;
        }
        // No new try: the human resumes when the window is back.
        Event::Error { .. } if facts.subscription => {
            goal.phase = GoalPhase::Paused;
            goal.reason = Some(GoalReason::Subscription);
            return false;
        }
        Event::Error { .. } => {
            goal.errors += 1;
            if goal.errors >= MAX_ERRORS {
                stop(goal, GoalReason::Errors);
                return false;
            }
        }
        _ => {
            goal.errors = 0;
            // The human answers, and the turn that follows goes on.
            if facts.asked {
                return false;
            }
            goal.note = said;
            let verdict = facts.check.as_ref().filter(|_| !busy).map(|c| c.outcome);
            if verdict == Some(Outcome::Done) {
                // The answer of the bot is in the thread: no report repeats it.
                goal.idle_turns = 0;
                goal.phase = GoalPhase::Reported;
                (goal.reason, goal.report) = (None, None);
                return false;
            }
            // Waiting is not a lack of progress.
            wait = busy;
            held = verdict == Some(Outcome::Wait);
            goal.idle_turns = if facts.calls == 0 && !busy && !held {
                goal.idle_turns + 1
            } else {
                0
            };
            if goal.idle_turns >= MAX_IDLE {
                stop(goal, GoalReason::NoProgress);
                return false;
            }
        }
    }
    let reached = if goal.turn >= goal.max_turns {
        Some(GoalReason::Turns)
    } else if remaining(goal).is_some_and(|left| left.is_zero()) {
        Some(GoalReason::Time)
    } else if cap_reached(goal) {
        Some(GoalReason::Cap)
    } else {
        None
    };
    match reached {
        Some(reason) => {
            stop(goal, reason);
            false
        }
        None if held => {
            goal.phase = GoalPhase::Paused;
            goal.reason = Some(GoalReason::Waiting);
            false
        }
        None => {
            goal.waiting = wait;
            !wait
        }
    }
}

/// The human stops the goal while it waits for background work, with the Stop
/// of a turn: none runs that would end it. The state, if it ran.
pub(crate) fn stop_waiting(slot: &Slot) -> Option<GoalState> {
    slot.change(|current| match current {
        Some(mut goal) if goal.phase == GoalPhase::Running => {
            stop(&mut goal, GoalReason::Stop);
            goal.waiting = false;
            Ok(Some(goal))
        }
        _ => Err("no goal runs".into()),
    })
    .ok()
    .flatten()
    // Stopped by another way: told again, after the wait it was told before.
    .or_else(|| slot.get().filter(|g| g.phase == GoalPhase::Stopped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> GoalState {
        GoalState {
            objective: "Move the tests".into(),
            phase: GoalPhase::Running,
            reason: None,
            turn: 3,
            max_turns: 20,
            cap_microusd: None,
            spent_microusd: 0,
            priced_calls: 0,
            unpriced_calls: 0,
            cost_partial: false,
            max_minutes: None,
            started_ms: 0,
            elapsed_ms: 0,
            report: None,
            errors: 0,
            idle_turns: 0,
            from_plan: false,
            note: None,
            waiting: false,
        }
    }

    #[test]
    fn the_nudge_reads_the_turn_and_the_limits_that_are_set() {
        let plain = nudge(&running(), None);
        assert_eq!((plain.turn, plain.max_turns), (4, 20));
        assert!(
            plain
                .text
                .starts_with("Keep working toward the goal: Move the tests. Turn 4 of 20.")
        );
        assert!(plain.text.contains("`goal_done`") && plain.text.contains("`ask_user`"));
        assert_eq!((plain.spent_microusd, plain.elapsed_minutes), (None, None));
        let capped = nudge(
            &GoalState {
                cap_microusd: Some(5_000_000),
                spent_microusd: 380_000,
                max_minutes: Some(120),
                elapsed_ms: 12 * 60_000,
                ..running()
            },
            None,
        );
        assert!(
            capped
                .text
                .contains("Turn 4 of 20, $0.38 of $5.00 spent, 12 of 120 minutes used.")
        );
        assert_eq!(capped.spent_microusd, Some(380_000));
    }

    #[test]
    fn the_meter_trips_once_the_cap_is_reached() {
        let meter = Meter::of(&GoalState {
            cap_microusd: Some(100),
            ..running()
        });
        assert!(meter.reached().is_none() && !meter.tripped());
        meter.charge(Some(60));
        meter.charge(None);
        assert!(meter.reached().is_none());
        meter.charge(Some(40));
        assert!(meter.reached().is_some() && meter.tripped());
        // No cap, no trip.
        let free = Meter::of(&running());
        free.charge(Some(1_000_000_000));
        assert!(free.reached().is_none());
    }

    /// Without background work.
    fn decide(goal: &mut GoalState, meter: &Meter, end: &Event, facts: &Facts, cut: bool) -> bool {
        super::decide(goal, meter, end, facts, cut, false)
    }

    #[test]
    fn background_work_is_waited_for_unless_the_turn_ends_or_blocks_the_goal() {
        let meter = Meter::default();
        let busy = |goal: &mut GoalState, end: &Event, facts: &Facts| {
            assert!(!goal.waiting);
            let next = super::decide(goal, &meter, end, facts, false, true);
            (next, goal.waiting, goal.phase)
        };
        let ok = Event::MessageEnd {
            id: 1,
            usage: Default::default(),
            stop_reason: None,
            cost_usd: None,
            cost_partial: false,
        };
        let idle = Facts::default();
        // The second turn without a tool call: not a lack of progress.
        let mut g = GoalState {
            idle_turns: 1,
            ..running()
        };
        let waits = (false, true, GoalPhase::Running);
        assert_eq!(busy(&mut g, &ok, &idle), waits);
        assert_eq!(g.idle_turns, 0);
        // The human is to answer first.
        let asked = Facts {
            asked: true,
            ..Facts::default()
        };
        let blocked = (false, false, GoalPhase::Running);
        assert_eq!(busy(&mut running(), &ok, &asked), blocked);
        // A failed turn is tried again at once.
        let bad = Event::Error {
            message: "x".into(),
        };
        let again = (true, false, GoalPhase::Running);
        assert_eq!(busy(&mut running(), &bad, &idle), again);
        // The limits hold.
        let limits = [
            GoalState {
                turn: 20,
                ..running()
            },
            GoalState {
                max_minutes: Some(5),
                elapsed_ms: 300_000,
                ..running()
            },
            GoalState {
                cap_microusd: Some(10),
                spent_microusd: 10,
                ..running()
            },
        ];
        for mut g in limits {
            let stopped = (false, false, GoalPhase::Stopped);
            assert_eq!(busy(&mut g, &ok, &idle), stopped);
        }
    }

    #[test]
    fn the_decision_follows_the_end_of_the_turn() {
        let ok = Event::MessageEnd {
            id: 1,
            usage: Default::default(),
            stop_reason: None,
            cost_usd: None,
            cost_partial: false,
        };
        let meter = Meter::default();
        let worked = Facts {
            calls: 2,
            ..Facts::default()
        };
        let mut g = running();
        assert!(decide(&mut g, &meter, &ok, &worked, false));
        assert_eq!(g.phase, GoalPhase::Running);
        // Two turns without a tool call.
        let idle = Facts::default();
        assert!(decide(&mut g, &meter, &ok, &idle, false));
        assert!(!decide(&mut g, &meter, &ok, &idle, false));
        assert_eq!(
            (g.phase, g.reason),
            (GoalPhase::Stopped, Some(GoalReason::NoProgress))
        );
        // The last turn used up.
        let mut g = GoalState {
            turn: 20,
            ..running()
        };
        assert!(!decide(&mut g, &meter, &ok, &worked, false));
        assert_eq!(g.reason, Some(GoalReason::Turns));
        // A report wins over the last turn.
        let mut g = GoalState {
            turn: 20,
            ..running()
        };
        let report = Facts {
            report: Some("done".into()),
            ..Facts::default()
        };
        assert!(!decide(&mut g, &meter, &ok, &report, false));
        assert_eq!(
            (g.phase, g.report.as_deref()),
            (GoalPhase::Reported, Some("done"))
        );
        // Questions pause the loop, nothing is stopped.
        let mut g = running();
        let asked = Facts {
            asked: true,
            ..Facts::default()
        };
        assert!(!decide(&mut g, &meter, &ok, &asked, false));
        assert_eq!((g.phase, g.idle_turns), (GoalPhase::Running, 0));
        // Three errors in a row; a good turn between resets the count.
        let bad = Event::Error {
            message: "x".into(),
        };
        let mut g = running();
        assert!(decide(&mut g, &meter, &bad, &idle, false));
        assert!(decide(&mut g, &meter, &bad, &idle, false));
        assert!(decide(&mut g, &meter, &ok, &worked, false));
        assert_eq!(g.errors, 0);
        assert!(decide(&mut g, &meter, &bad, &idle, false));
        assert!(decide(&mut g, &meter, &bad, &idle, false));
        assert!(!decide(&mut g, &meter, &bad, &idle, false));
        assert_eq!(g.reason, Some(GoalReason::Errors));
        // The quota of the subscription pauses, without a new try.
        let mut g = running();
        let quota = Facts {
            subscription: true,
            ..Facts::default()
        };
        assert!(!decide(&mut g, &meter, &bad, &quota, false));
        assert_eq!(
            (g.phase, g.reason),
            (GoalPhase::Paused, Some(GoalReason::Subscription))
        );
        // Stop, and the time that ran out.
        let cut = Event::Cancelled { id: 1 };
        let mut g = running();
        assert!(!decide(&mut g, &meter, &cut, &idle, false));
        assert_eq!(g.reason, Some(GoalReason::Stop));
        let mut g = running();
        assert!(!decide(&mut g, &meter, &cut, &idle, true));
        assert_eq!(g.reason, Some(GoalReason::Time));
    }
}
