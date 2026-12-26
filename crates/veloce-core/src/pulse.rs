//! What an open conversation is doing, in short: the part of a `Pulse` that
//! the events build up. The rest (state, permission, goal) comes from the
//! hub's status.

use veloce_proto::{Event, PlanPhase, PulseCall, PulseJudged, PulseTool, ToolStatus};

/// Longest summary of the arguments of a tool, in characters.
const SUMMARY: usize = 200;
/// Verdicts of the judge kept.
const JUDGED: usize = 5;
/// Tool calls remembered by name, to say what a verdict is about.
const NAMES: usize = 32;

#[derive(Default)]
pub(crate) struct Tracker {
    pub last_tool: Option<PulseTool>,
    pub calls: Vec<PulseCall>,
    pub judged: Vec<PulseJudged>,
    /// Size of the last series of `ask_user`.
    pub questions: usize,
    pub plan: Option<PlanPhase>,
    /// `(call_id, tool)`, the newest last.
    names: Vec<(String, String)>,
}

/// The `ask` call that carries an event, and the event inside.
type Carried<'a> = (Option<(&'a Option<String>, &'a str)>, &'a Event);

/// A bot that works for another sends its events wrapped, possibly several
/// times: the call is the outermost one.
fn peel(event: &Event) -> Carried<'_> {
    let Event::Delegated {
        call_id,
        bot,
        event: inner,
        ..
    } = event
    else {
        return (None, event);
    };
    let mut inner = inner.as_ref();
    while let Event::Delegated { event, .. } = inner {
        inner = event;
    }
    (Some((call_id, bot)), inner)
}

/// The arguments that say what a call works on, the most telling first.
const TELLING: [&str; 10] = [
    "command", "pattern", "path", "url", "query", "question", "task", "to", "name", "text",
];

/// What a call works on, on one line and cut short. Never JSON: without a
/// text among the arguments, there is nothing to show.
fn summary(arguments: &serde_json::Value) -> String {
    let Some(arguments) = arguments.as_object() else {
        return String::new();
    };
    let text = |value: &serde_json::Value| {
        let words: Vec<&str> = value.as_str()?.split_whitespace().collect();
        (!words.is_empty()).then(|| words.join(" "))
    };
    let line = TELLING
        .iter()
        .find_map(|key| arguments.get(*key).and_then(text))
        .or_else(|| arguments.values().find_map(text))
        .unwrap_or_default();
    let mut short: String = line.chars().take(SUMMARY).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

impl Tracker {
    /// `plan`: where the plan stands when the conversation opens.
    pub fn new(plan: Option<PlanPhase>) -> Self {
        Self {
            plan,
            ..Self::default()
        }
    }

    /// The call of a consulted bot in `calls`; it is added if new.
    fn call(&mut self, id: &Option<String>, bot: &str, now: u64) -> &mut PulseCall {
        let at = self
            .calls
            .iter()
            .position(|c| c.call_id == *id && (id.is_some() || c.bot == bot))
            .unwrap_or_else(|| {
                self.calls.push(PulseCall {
                    bot: bot.to_owned(),
                    call_id: id.clone(),
                    ticket: None,
                    background: false,
                    started_at: now,
                    last_tool: None,
                });
                self.calls.len() - 1
            });
        &mut self.calls[at]
    }

    /// Takes the event into account. `now` is in milliseconds.
    pub fn apply(&mut self, event: &Event, now: u64) {
        let (carried, inner) = peel(event);
        // Only what the bot of the conversation, or a consulted one, runs.
        if carried.is_none() && matches!(inner, Event::ToolResult { .. }) {
            self.finish_call(inner);
        }
        let slot = match carried {
            Some((id, bot)) => &mut self.call(id, bot, now).last_tool,
            None => &mut self.last_tool,
        };
        match inner {
            Event::ToolCallRequested { call, .. } => {
                *slot = Some(PulseTool {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    summary: summary(&call.arguments),
                    status: ToolStatus::Running,
                });
                self.names.push((call.id.clone(), call.name.clone()));
                if self.names.len() > NAMES {
                    self.names.remove(0);
                }
            }
            Event::ToolResult {
                call_id, is_error, ..
            } => {
                if let Some(tool) = slot.as_mut().filter(|t| t.call_id == *call_id) {
                    tool.status = if *is_error {
                        ToolStatus::Error
                    } else {
                        ToolStatus::Ok
                    };
                }
            }
            Event::Judged {
                call_id,
                allowed,
                reason,
                ..
            } => {
                let tool = self
                    .names
                    .iter()
                    .rfind(|(id, _)| id == call_id)
                    .map(|(_, name)| name.clone());
                self.judged.push(PulseJudged {
                    call_id: call_id.clone(),
                    tool,
                    allowed: *allowed,
                    reason: reason.clone(),
                    at: now,
                });
                let extra = self.judged.len().saturating_sub(JUDGED);
                self.judged.drain(..extra);
            }
            // What follows concerns the bot of the conversation itself.
            _ if carried.is_some() => {}
            Event::AskSent {
                call_id,
                ticket,
                bot,
                ..
            } if !bot.is_empty() => {
                let call = self.call(&Some(call_id.clone()), bot, now);
                call.background = true;
                call.ticket = Some(*ticket);
            }
            Event::AskAnswered { call_id, .. } => {
                self.calls.retain(|c| c.call_id.as_deref() != Some(call_id));
            }
            Event::Questions { questions, .. } => self.questions = questions.len(),
            Event::Plan { plan } => self.plan = plan.as_ref().map(|p| p.phase),
            _ => {}
        }
    }

    /// The result of an `ask` that is not in the background ends its call.
    fn finish_call(&mut self, result: &Event) {
        if let Event::ToolResult { call_id, .. } = result {
            self.calls
                .retain(|c| c.background || c.call_id.as_deref() != Some(call_id));
        }
    }

    /// A turn is over: the last tool stays, but one still running is no more.
    /// The asks in the background go on; `all` drops them too (the session
    /// is gone).
    pub fn end_turn(&mut self, all: bool) {
        for tool in self
            .last_tool
            .iter_mut()
            .chain(self.calls.iter_mut().filter_map(|c| c.last_tool.as_mut()))
        {
            if tool.status == ToolStatus::Running {
                tool.status = ToolStatus::Error;
            }
        }
        self.calls.retain(|c| c.background && !all);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use veloce_proto::ToolCall;

    use super::*;

    fn requested(id: &str, name: &str) -> Event {
        Event::ToolCallRequested {
            id: 1,
            call: ToolCall {
                id: id.into(),
                name: name.into(),
                arguments: json!({"path": "a"}),
            },
        }
    }

    fn judged(id: &str, allowed: bool) -> Event {
        Event::Judged {
            id: 1,
            call_id: id.into(),
            allowed,
            reason: format!("because {id}"),
        }
    }

    fn delegated(call: &str, bot: &str, event: Event) -> Event {
        Event::Delegated {
            id: 1,
            call_id: Some(call.into()),
            bot: bot.into(),
            event: Box::new(event),
        }
    }

    fn result(id: &str, is_error: bool) -> Event {
        Event::ToolResult {
            id: 1,
            call_id: id.into(),
            content: String::new(),
            is_error,
        }
    }

    #[test]
    fn the_judge_is_kept_five_deep_with_the_tool_when_it_is_known() {
        let mut t = Tracker::default();
        t.apply(&requested("c0", "shell"), 1);
        for n in 0..7 {
            t.apply(&judged(&format!("c{n}"), n % 2 == 0), 10 + n);
        }
        let ids: Vec<_> = t.judged.iter().map(|j| j.call_id.as_str()).collect();
        assert_eq!(ids, ["c2", "c3", "c4", "c5", "c6"]);
        assert!(t.judged[0].allowed && !t.judged[1].allowed);
        assert_eq!(t.judged[4].at, 16);
        // `c0` left; a verdict on a call that was seen has its tool.
        t.apply(&requested("c9", "write"), 1);
        t.apply(&judged("c9", true), 20);
        assert_eq!(t.judged.last().unwrap().tool.as_deref(), Some("write"));
        assert_eq!(t.judged[0].tool, None);
    }

    #[test]
    fn a_consulted_bot_has_its_own_last_tool_even_nested() {
        let mut t = Tracker::default();
        t.apply(&requested("ask1", "ask"), 1);
        let inner = delegated("deep", "z", requested("w", "write"));
        t.apply(&delegated("ask1", "x", inner), 2);
        t.apply(&delegated("ask1", "x", result("w", false)), 3);
        assert_eq!(t.calls.len(), 1);
        let call = &t.calls[0];
        assert_eq!((call.bot.as_str(), call.started_at), ("x", 2));
        assert_eq!(call.last_tool.as_ref().unwrap().status, ToolStatus::Ok);
        assert_eq!(t.last_tool.as_ref().unwrap().name, "ask");
        // Its result ends the call.
        t.apply(&result("ask1", false), 4);
        assert!(t.calls.is_empty());
        assert_eq!(t.last_tool.as_ref().unwrap().status, ToolStatus::Ok);
    }

    #[test]
    fn a_call_in_the_background_outlives_the_turn_until_its_answer() {
        let mut t = Tracker::default();
        t.apply(&requested("ask1", "ask"), 1);
        t.apply(&delegated("ask1", "x", requested("r", "read")), 2);
        t.apply(
            &Event::AskSent {
                id: 1,
                call_id: "ask1".into(),
                ticket: 3,
                bot: "x".into(),
                command: None,
            },
            3,
        );
        // A command in the background is not a bot.
        t.apply(
            &Event::AskSent {
                id: 1,
                call_id: "sh".into(),
                ticket: 4,
                bot: String::new(),
                command: Some("make".into()),
            },
            3,
        );
        // Only a ticket comes back, which is not the end.
        t.apply(&result("ask1", false), 4);
        assert_eq!(t.calls.len(), 1);
        assert_eq!((t.calls[0].background, t.calls[0].ticket), (true, Some(3)));

        t.end_turn(false);
        assert_eq!(t.calls.len(), 1);
        // The tool it was running when the turn ended is no more.
        assert_eq!(
            t.calls[0].last_tool.as_ref().unwrap().status,
            ToolStatus::Error
        );
        t.apply(
            &Event::AskAnswered {
                id: 2,
                call_id: "ask1".into(),
                ticket: 3,
                bot: "x".into(),
                content: String::new(),
                is_error: false,
                command: None,
            },
            9,
        );
        assert!(t.calls.is_empty());
    }

    #[test]
    fn the_end_of_a_turn_drops_the_calls_in_the_foreground_and_keeps_the_tool() {
        let mut t = Tracker::default();
        t.apply(&requested("ask1", "ask"), 1);
        t.apply(&delegated("ask1", "x", requested("r", "read")), 2);
        t.end_turn(false);
        assert!(t.calls.is_empty());
        let tool = t.last_tool.unwrap();
        assert_eq!(
            (tool.name.as_str(), tool.status),
            ("ask", ToolStatus::Error)
        );
    }

    #[test]
    fn a_summary_is_plain_text_never_json() {
        assert_eq!(
            summary(&json!({"command": "ls\n  -l", "timeout": 5})),
            "ls -l"
        );
        assert_eq!(summary(&json!({"path": "src", "pattern": "foo"})), "foo");
        assert_eq!(summary(&json!({"title": "Bug"})), "Bug");
        assert_eq!(summary(&json!({"questions": [{"title": "x"}]})), "");
        assert_eq!(summary(&json!({})), "");
        assert_eq!(summary(&json!(null)), "");
    }

    #[test]
    fn questions_and_plans_are_remembered() {
        let mut t = Tracker::new(None);
        t.apply(
            &Event::Questions {
                call_id: "q".into(),
                questions: Vec::new(),
            },
            1,
        );
        assert_eq!(t.questions, 0);
        t.apply(&Event::Plan { plan: None }, 1);
        assert_eq!(t.plan, None);
        assert_eq!(
            Tracker::new(Some(PlanPhase::Approved)).plan,
            Some(PlanPhase::Approved)
        );
    }
}
