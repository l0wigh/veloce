//! What happened since the running turn started, replayed to a window that
//! opens a conversation meanwhile: with the history, which lacks that turn,
//! it shows what a window there from the start shows.
//!
//! Consecutive pieces of text are merged. Past [`LIMIT`], the oldest detail is
//! lost: text first from its beginning, a finished call with all it holds. A
//! call still running is always kept, so is what the user wrote.

use std::collections::HashSet;

use veloce_proto::{Event, NoDiff};

/// Bytes kept, roughly: more only if what cannot be lost needs it.
const LIMIT: usize = 1 << 20;
/// Bytes of diffs kept for a turn, apart from [`LIMIT`]: a list of changed
/// files is never trimmed away; past this, the diffs that follow are left out.
/// Every opening of the conversation sends them, to phones too.
const DIFFS: usize = 1 << 20;
/// How far back a piece of text is looked for, past those of other bots.
const REACH: usize = 32;

pub(crate) struct Journal {
    /// Each event with its size.
    entries: Vec<(Event, usize)>,
    size: usize,
    /// Size at which the next trimming happens: never at each event.
    full: usize,
    /// What the consulted bots did and trimming took out, not yet handed over
    /// by [`Journal::take_lost`]: it belongs in the traces.
    lost: Vec<Event>,
    /// Bytes of diffs of the turn.
    diffs: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            size: 0,
            full: LIMIT,
            lost: Vec::new(),
            diffs: 0,
        }
    }
}

/// The text of a piece of text, however deep in calls.
fn text_mut(event: &mut Event) -> Option<&mut String> {
    match event {
        Event::Delegated { event, .. } => text_mut(event),
        Event::Delta { text, .. } | Event::ReasoningDelta { text, .. } => Some(text),
        _ => None,
    }
}

/// Appends `new` to `old` if both are pieces of the same text. `None` if they
/// come from two different bots.
fn merge(old: &mut Event, new: &Event) -> Option<bool> {
    match (old, new) {
        (
            Event::Delegated {
                id,
                call_id,
                bot,
                event,
            },
            Event::Delegated {
                id: i,
                call_id: c,
                bot: b,
                event: e,
            },
        ) if id == i && call_id == c && bot == b => merge(event, e),
        (Event::Delegated { .. }, _) | (_, Event::Delegated { .. }) => None,
        (Event::Delta { id, text }, Event::Delta { id: i, text: t })
        | (Event::ReasoningDelta { id, text }, Event::ReasoningDelta { id: i, text: t })
            if id == i =>
        {
            text.push_str(t);
            Some(true)
        }
        _ => Some(false),
    }
}

/// The calls an event comes from, outermost first, and the event itself.
fn unwrapped(mut event: &Event) -> (Vec<&str>, &Event) {
    let mut calls = Vec::new();
    while let Event::Delegated {
        call_id,
        event: inner,
        ..
    } = event
    {
        calls.push(call_id.as_deref().unwrap_or_default());
        event = inner;
    }
    (calls, event)
}

/// The calls that will have no more events: result given and, for a background
/// ask, answered.
fn finished(entries: &[(Event, usize)]) -> HashSet<Vec<String>> {
    let (mut done, mut sent, mut answered) = (HashSet::new(), HashSet::new(), HashSet::new());
    for (event, _) in entries {
        let (mut calls, event) = unwrapped(event);
        let (set, call) = match event {
            Event::ToolResult { call_id, .. } => (&mut done, call_id),
            Event::AskSent { call_id, .. } => (&mut sent, call_id),
            Event::AskAnswered { call_id, .. } => (&mut answered, call_id),
            _ => continue,
        };
        calls.push(call);
        set.insert(calls.into_iter().map(str::to_owned).collect::<Vec<_>>());
    }
    done.retain(|call| !sent.contains(call) || answered.contains(call));
    done
}

/// Loses up to `excess` bytes of an event; what is left of its size, `None` if
/// nothing is.
fn cut(event: &mut Event, size: usize, excess: usize) -> Option<usize> {
    match event {
        Event::Delegated { event, .. } => cut(event, size, excess),
        Event::Delta { text, .. } | Event::ReasoningDelta { text, .. } => {
            if text.len() <= excess {
                return None;
            }
            let mut at = excess;
            while !text.is_char_boundary(at) {
                at += 1;
            }
            text.drain(..at);
            Some(size.saturating_sub(at))
        }
        Event::Warning { .. } | Event::Compacting { .. } | Event::Compacted { .. } => None,
        _ => Some(size),
    }
}

impl Journal {
    pub fn push(&mut self, event: &Event) {
        if matches!(unwrapped(event).1, Event::FilesChanged { .. }) {
            let mut event = event.clone();
            self.bound(&mut event);
            self.entries.push((event, 0));
        } else if !self.merged(event) {
            let size = serde_json::to_string(event).map_or(0, |s| s.len());
            self.size += size;
            self.entries.push((event.clone(), size));
        }
        if self.size > self.full {
            self.trim();
        }
    }

    /// Counts the diffs of a list of changed files; past [`DIFFS`], leaves
    /// them out and says so.
    fn bound(&mut self, event: &mut Event) {
        match event {
            Event::Delegated { event, .. } => self.bound(event),
            Event::FilesChanged { files, .. } => {
                for file in files {
                    let size = file.diff.as_ref().map_or(0, String::len);
                    if self.diffs + size > DIFFS {
                        (file.diff, file.why_no_diff) = (None, Some(NoDiff::Large));
                    } else {
                        self.diffs += size;
                    }
                }
            }
            _ => {}
        }
    }

    fn merged(&mut self, event: &Event) -> bool {
        let (_, piece) = unwrapped(event);
        let (Event::Delta { text, .. } | Event::ReasoningDelta { text, .. }) = piece else {
            return false;
        };
        for (old, size) in self.entries.iter_mut().rev().take(REACH) {
            // What follows these goes elsewhere on screen.
            if matches!(old, Event::UserMessage { .. } | Event::Absorbed { .. }) {
                break;
            }
            match merge(old, event) {
                Some(true) => {
                    *size += text.len();
                    self.size += text.len();
                    return true;
                }
                Some(false) => break,
                None => {}
            }
        }
        false
    }

    /// Makes room for a quarter of the limit, oldest first.
    fn trim(&mut self) {
        let finished = finished(&self.entries);
        let mut excess = self.size.saturating_sub(LIMIT / 4 * 3);
        let mut gone: HashSet<Vec<String>> = HashSet::new();
        let mut lost = Vec::new();
        self.entries.retain_mut(|(event, size)| {
            let (calls, inner) = unwrapped(event);
            let mut path: Vec<String> = calls.into_iter().map(str::to_owned).collect();
            let inside = (1..=path.len()).any(|n| gone.contains(&path[..n]));
            let own = match inner {
                Event::ToolCallRequested { call, .. } => Some(call.id.clone()),
                Event::ToolResult { call_id, .. }
                | Event::Judged { call_id, .. }
                | Event::PermissionAsked { call_id, .. }
                | Event::AskSent { call_id, .. }
                | Event::AskAnswered { call_id, .. } => Some(call_id.clone()),
                _ => None,
            };
            let requested = matches!(inner, Event::ToolCallRequested { .. });
            path.extend(own);
            let mut dropped = inside || gone.contains(&path);
            if !dropped && excess > 0 && requested && finished.contains(&path) {
                gone.insert(path);
                dropped = true;
            }
            let before = (dropped || excess > 0)
                .then(|| matches!(event, Event::Delegated { .. }).then(|| event.clone()))
                .flatten();
            let left = match dropped {
                true => None,
                false if excess == 0 => Some(*size),
                false => cut(event, *size, excess),
            };
            // The traces keep what the journal lets go of.
            if let Some(mut old) = before {
                match left {
                    None => lost.push(old),
                    Some(_) => {
                        if let (Some(was), Some(is)) = (text_mut(&mut old), text_mut(event)) {
                            let cut = was.len().saturating_sub(is.len());
                            if cut > 0 {
                                was.truncate(cut);
                                lost.push(old);
                            }
                        }
                    }
                }
            }
            excess = excess.saturating_sub(*size - left.unwrap_or(0));
            *size = left.unwrap_or(0);
            left.is_some()
        });
        self.lost.extend(lost);
        self.size = self.entries.iter().map(|(_, size)| size).sum();
        self.full = LIMIT.max(self.size + LIMIT / 4);
    }

    /// What the consulted bots did and trimming took out since the last call,
    /// oldest first.
    pub fn take_lost(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.lost)
    }

    /// The permission request of `call` has been answered: not to be shown as
    /// waiting anymore.
    pub fn answered(&mut self, call: &str) {
        self.entries.retain(|(event, size)| {
            let waiting = matches!(unwrapped(event).1,
                Event::PermissionAsked { call_id, .. } if call_id == call);
            if waiting {
                self.size -= size;
            }
            !waiting
        });
    }

    /// A turn is over and in the history. Only the messages it did not read
    /// are left: the first one, unless a goal started the turn by itself, and
    /// those it absorbed are its own.
    pub fn turn_over(&mut self) {
        let nudged = |(event, _): &(Event, usize)| matches!(event, Event::Nudged { .. });
        let own = usize::from(!self.entries.iter().any(nudged));
        let read = own
            + self
                .entries
                .iter()
                .map(|(event, _)| match event {
                    Event::Absorbed { count, .. } => *count,
                    _ => 0,
                })
                .sum::<usize>();
        let mut messages = 0;
        self.entries.retain(|(event, _)| {
            matches!(event, Event::UserMessage { .. }) && {
                messages += 1;
                messages > read
            }
        });
        self.size = self.entries.iter().map(|(_, size)| size).sum();
        self.full = LIMIT;
        self.diffs = 0;
    }

    /// What the turn that `end` closes showed besides its messages, to keep:
    /// the files its calls changed, what the bot learned, then the usage line
    /// of a finished turn.
    pub fn notes(&self, end: &Event) -> Vec<Event> {
        let learned =
            self.entries.iter().map(|(event, _)| event).filter(|event| {
                matches!(event, Event::Learned { .. } | Event::FilesChanged { .. })
            });
        learned
            .chain(Some(end).filter(|e| matches!(e, Event::MessageEnd { .. })))
            .cloned()
            .collect()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn events(&self) -> Vec<Event> {
        self.entries
            .iter()
            .map(|(event, _)| event.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use veloce_proto::ToolCall;

    use super::*;

    fn delta(text: &str) -> Event {
        Event::Delta {
            id: 1,
            text: text.into(),
        }
    }

    fn call(id: &str) -> Event {
        Event::ToolCallRequested {
            id: 1,
            call: ToolCall {
                id: id.into(),
                name: "shell".into(),
                arguments: serde_json::json!({}),
            },
        }
    }

    fn result(id: &str, content: String) -> Event {
        Event::ToolResult {
            id: 1,
            call_id: id.into(),
            content,
            is_error: false,
        }
    }

    fn under(call: &str, event: Event) -> Event {
        Event::Delegated {
            id: 1,
            call_id: Some(call.into()),
            bot: format!("bot-{call}"),
            event: Box::new(event),
        }
    }

    fn said(text: &str) -> Event {
        Event::UserMessage {
            text: text.into(),
            attachments: Vec::new(),
            call_id: None,
            replies: Vec::new(),
            spoken: false,
        }
    }

    fn journal(events: &[Event]) -> Journal {
        let mut journal = Journal::default();
        events.iter().for_each(|e| journal.push(e));
        journal
    }

    #[test]
    fn pieces_of_one_text_are_merged_even_between_those_of_other_bots() {
        let merged = journal(&[
            under("a", delta("x")),
            under("b", delta("y")),
            under("a", delta("x")),
            under("b", delta("y")),
        ]);
        assert_eq!(
            merged.events(),
            [under("a", delta("xx")), under("b", delta("yy"))]
        );
        let apart = [delta("a"), said("m"), delta("b"), call("1"), delta("c")];
        assert_eq!(journal(&apart).events(), apart);
    }

    #[test]
    fn a_long_text_loses_its_beginning() {
        let piece = "é".repeat(1000);
        let mut long = Journal::default();
        for _ in 0..2000 {
            long.push(&delta(&piece));
        }
        long.push(&delta("end"));
        let [Event::Delta { text, .. }] = &long.events()[..] else {
            panic!("{}", long.entries.len());
        };
        assert!(
            text.len() <= LIMIT && text.len() > LIMIT / 2,
            "{}",
            text.len()
        );
        assert!(text.ends_with("end"));
    }

    #[test]
    fn what_a_consulted_bot_lost_to_trimming_is_handed_over() {
        let piece = "é".repeat(1000);
        let mut long = Journal::default();
        for _ in 0..2000 {
            long.push(&under("a", delta(&piece)));
        }
        long.push(&under("a", delta("end")));
        let text = |e: &Event| match unwrapped(e).1 {
            Event::Delta { text, .. } => text.clone(),
            other => panic!("{other:?}"),
        };
        let lost = long.take_lost();
        assert!(!lost.is_empty());
        assert!(long.take_lost().is_empty());
        // Nothing disappears: what was cut is the beginning of the text.
        let all: String = lost.iter().chain(&long.events()).map(text).collect();
        assert_eq!(all.len(), 2000 * piece.len() + 3);
        assert!(all.ends_with("end") && all.starts_with('é'));

        // A finished call goes whole, in its order.
        let big = "r".repeat(LIMIT / 2);
        let mut calls = journal(&[
            call("old"),
            under("old", delta("inside")),
            result("old", big.clone()),
            call("new"),
            result("new", big),
            call("last"),
        ]);
        calls.push(&under("old", delta(&"z".repeat(LIMIT / 2))));
        let lost = calls.take_lost();
        assert!(lost.contains(&under("old", delta("inside"))));
    }

    #[test]
    fn a_finished_call_is_lost_whole_and_a_running_one_is_kept() {
        let big = "r".repeat(LIMIT / 2);
        let asked = Event::PermissionAsked {
            id: 1,
            call_id: "run".into(),
            summary: "s".into(),
            reason: "r".into(),
            expires_at: Some(1),
        };
        let kept = journal(&[
            said("go"),
            call("run"),
            asked.clone(),
            call("old"),
            under("old", delta("inside")),
            result("old", big.clone()),
            call("back"),
            Event::AskSent {
                id: 1,
                call_id: "back".into(),
                ticket: 1,
                bot: "x".into(),
                command: None,
            },
            result("back", "#1".into()),
            call("new"),
            result("new", big.clone()),
            call("last"),
            result("last", "ok".into()),
        ])
        .events();
        let calls: Vec<&str> = kept
            .iter()
            .filter_map(|e| match e {
                Event::ToolCallRequested { call, .. } => Some(call.id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(calls, ["run", "back", "new", "last"]);
        assert!(kept.contains(&said("go")) && kept.contains(&asked));
        assert!(!kept.contains(&under("old", delta("inside"))));
        assert!(
            !kept
                .iter()
                .any(|e| matches!(e, Event::ToolResult { call_id, .. } if call_id == "old"))
        );
    }

    #[test]
    fn a_command_still_running_is_kept_and_an_over_one_goes_whole() {
        let sent = |call: &str, ticket| Event::AskSent {
            id: 1,
            call_id: call.into(),
            ticket,
            bot: String::new(),
            command: Some("make".into()),
        };
        let over = Event::AskAnswered {
            id: 1,
            call_id: "over".into(),
            ticket: 1,
            bot: String::new(),
            content: "r".repeat(LIMIT / 2),
            is_error: false,
            command: Some("make".into()),
        };
        let kept = journal(&[
            call("over"),
            sent("over", 1),
            result("over", "#1".into()),
            call("running"),
            sent("running", 2),
            result("running", "#2".into()),
            over,
            call("new"),
            result("new", "r".repeat(LIMIT / 2 + 1)),
        ])
        .events();
        assert!(kept.contains(&call("running")) && kept.contains(&sent("running", 2)));
        assert!(!kept.contains(&call("over")) && !kept.contains(&sent("over", 1)));
    }

    fn learned(subject: &str) -> Event {
        Event::Learned {
            id: 1,
            summary: format!("memory_save {subject}"),
            tool: "memory_save".into(),
            subject: subject.into(),
            result: "Saved".into(),
        }
    }

    fn ended() -> Event {
        Event::MessageEnd {
            id: 1,
            usage: veloce_proto::Usage {
                input_tokens: 10,
                output_tokens: 5,
                ..Default::default()
            },
            stop_reason: None,
            cost_usd: Some(0.5),
            cost_partial: false,
        }
    }

    #[test]
    fn what_was_learned_and_the_usage_are_kept_for_the_history() {
        let turn = journal(&[
            said("go"),
            delta("a"),
            learned("x"),
            under("q", learned("y")),
            learned("z"),
        ]);
        assert_eq!(turn.notes(&ended()), [learned("x"), learned("z"), ended()]);
        // A turn that did not finish has no usage line.
        let stopped = Event::Cancelled { id: 1 };
        assert_eq!(turn.notes(&stopped), [learned("x"), learned("z")]);
        assert!(journal(&[delta("a")]).notes(&stopped).is_empty());
    }

    #[test]
    fn a_lesson_survives_the_trimming_of_a_long_turn() {
        let mut long = journal(&[learned("x")]);
        for _ in 0..2000 {
            long.push(&delta(&"é".repeat(1000)));
        }
        assert_eq!(long.notes(&Event::Cancelled { id: 1 }), [learned("x")]);
    }

    #[test]
    fn the_end_of_a_turn_leaves_the_messages_it_did_not_read() {
        let absorbed = Event::Absorbed { id: 1, count: 1 };
        let mut left = journal(&[
            said("first"),
            delta("a"),
            said("read"),
            absorbed,
            said("waiting"),
            delta("b"),
        ]);
        left.turn_over();
        assert_eq!(left.events(), [said("waiting")]);
        left.turn_over();
        assert!(left.events().is_empty() && left.size == 0);
    }

    /// The turn of a goal starts without a message: the first one is not its own.
    #[test]
    fn the_end_of_a_goal_turn_leaves_the_message_it_did_not_read() {
        let nudged = Event::Nudged {
            nudge: serde_json::from_value(serde_json::json!({
                "turn": 2, "max_turns": 20, "text": "go on"
            }))
            .unwrap(),
        };
        let absorbed = Event::Absorbed { id: 1, count: 1 };
        let mut left = journal(&[nudged.clone(), delta("a"), said("waiting")]);
        left.turn_over();
        assert_eq!(left.events(), [said("waiting")]);
        let mut left = journal(&[nudged, said("read"), absorbed, said("waiting")]);
        left.turn_over();
        assert_eq!(left.events(), [said("waiting")]);
    }
}
