//! When a turn that ends is worth taking stock of.

use std::collections::HashMap;

use veloce_proto::{ContentPart, Message, Role};

use super::reflect::LEARNING;

/// Steps from which a turn is long enough to have taught something.
const LONG_TURN: usize = 15;
/// Failures in a row of a tool that make its next success an error overcome.
const FAILURES: u32 = 2;
/// How the result of a call that did not run, or not to its end, starts.
const NOT_RUN: &[&str] = &[
    "refused by",
    "interrupted",
    "no answer to the permission request",
];

/// Whether an error says that the call did not run, rather than that it failed.
pub(super) fn not_run(error: &str) -> bool {
    NOT_RUN.iter().any(|p| error.starts_with(p))
        || error.ends_with(" is not available in plan mode")
}

/// Whether the turn that ends is to be reflected on. `turn` holds its
/// messages, the last answer included; `messages` is the rank of the message
/// of the human in the conversation, 0 if unknown.
pub(super) fn due(turn: &[Message], messages: u64, every: u64) -> bool {
    if every == 0 {
        return false;
    }
    let mut tools = HashMap::new();
    let mut failures = HashMap::new();
    let (mut steps, mut overcome) = (0, false);
    for message in turn {
        steps += usize::from(message.role == Role::Assistant);
        for part in &message.content {
            match part {
                ContentPart::ToolCall(call) => {
                    tools.insert(&call.id, call.name.as_str());
                }
                ContentPart::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => {
                    let Some(&tool) = tools.get(call_id) else {
                        continue;
                    };
                    // Only errors: what a command prints may start the same way.
                    if *is_error && not_run(content) {
                        continue;
                    }
                    let failed: &mut u32 = failures.entry(tool).or_default();
                    if *is_error {
                        *failed += 1;
                    } else if LEARNING.contains(&tool) {
                        return false;
                    } else {
                        overcome |= *failed >= FAILURES;
                        *failed = 0;
                    }
                }
                _ => {}
            }
        }
    }
    steps >= LONG_TURN || overcome || (messages > 0 && messages.is_multiple_of(every))
}

#[cfg(test)]
mod tests {
    use veloce_proto::ToolCall;

    use super::*;

    const OK: (bool, &str) = (false, "done");
    const KO: (bool, &str) = (true, "exit status: 1\n");

    type Steps<'a> = &'a [&'a [(&'a str, (bool, &'a str))]];

    /// One step per group of calls: the answer of the bot, then the results.
    fn turn(steps: Steps) -> Vec<Message> {
        let mut messages = Vec::new();
        for (step, calls) in steps.iter().enumerate() {
            let (mut asked, mut results) = (Vec::new(), Vec::new());
            for (i, &(name, (is_error, content))) in calls.iter().enumerate() {
                let id = format!("{step}-{i}");
                asked.push(ContentPart::ToolCall(ToolCall {
                    id: id.clone(),
                    name: name.into(),
                    arguments: serde_json::Value::Null,
                }));
                results.push(ContentPart::ToolResult {
                    call_id: id,
                    content: content.into(),
                    is_error,
                });
            }
            messages.push(Message {
                role: Role::Assistant,
                content: asked,
            });
            messages.push(Message {
                role: Role::Tool,
                content: results,
            });
        }
        messages
    }

    #[test]
    fn long_turns_and_every_so_many_messages() {
        let answers = |n| vec![Message::text(Role::Assistant, "ok"); n];
        for (steps, messages, every, expected) in [
            (0, 0, 10, false),
            (0, 10, 10, true),
            (1, 0, 1, false),
            (1, 1, 1, true),
            (1, 9, 10, false),
            (1, 20, 10, true),
            (14, 0, 10, false),
            (15, 0, 10, true),
            (15, 10, 0, false),
        ] {
            let got = due(&answers(steps), messages, every);
            assert_eq!(got, expected, "{steps} steps, {messages}/{every}");
        }
    }

    #[test]
    fn errors_overcome_and_lessons_already_recorded() {
        let sh = |r| ("shell", r);
        let refused = (true, "refused by the user");
        let denied = (true, "refused by policy: no");
        let cut = (true, "interrupted");
        let printed = (true, "exit status: 1\nrefused by the user");
        let quoted = (false, "interrupted");
        let cases: &[(&str, Steps, bool)] = &[
            ("one failure", &[&[sh(KO)], &[sh(OK)]], false),
            ("two failures", &[&[sh(KO)], &[sh(KO)], &[sh(OK)]], true),
            ("never succeeds", &[&[sh(KO)], &[sh(KO)], &[sh(KO)]], false),
            ("in one step", &[&[sh(KO), sh(KO), sh(OK)]], true),
            ("order of the calls", &[&[sh(KO), sh(OK), sh(KO)]], false),
            (
                "a success resets",
                &[&[sh(KO)], &[sh(OK)], &[sh(KO)], &[sh(OK)]],
                false,
            ),
            (
                "another tool in between",
                &[&[sh(KO)], &[("read", OK)], &[sh(KO)], &[sh(OK)]],
                true,
            ),
            (
                "one failure of each of two tools",
                &[&[sh(KO)], &[("edit", KO)], &[sh(OK), ("edit", OK)]],
                false,
            ),
            (
                "success of another tool",
                &[&[sh(KO)], &[sh(KO)], &[("edit", OK)]],
                false,
            ),
            (
                "not run is no failure",
                &[&[sh(refused), sh(denied), sh(cut), sh(OK)]],
                false,
            ),
            (
                "not run does not reset",
                &[&[sh(KO), sh(refused), sh(KO), sh(cut), sh(OK)]],
                true,
            ),
            (
                "only the start counts",
                &[&[sh(printed), sh(KO), sh(OK)]],
                true,
            ),
            (
                "a success may say so",
                &[&[sh(KO), sh(KO), sh(quoted)]],
                true,
            ),
        ];
        for (name, steps, expected) in cases {
            assert_eq!(due(&turn(steps), 0, 10), *expected, "{name}");
        }
        // What was already recorded wins over every reason to reflect.
        for tool in LEARNING {
            for (result, expected) in [(OK, false), (KO, true), (refused, true)] {
                let messages = turn(&[&[(tool, result)]]);
                assert_eq!(due(&messages, 10, 10), expected, "{tool} {result:?}");
            }
        }
    }

    #[test]
    fn answers_and_results_without_a_call_are_ignored() {
        let result = |call_id: &str, is_error| ContentPart::ToolResult {
            call_id: call_id.into(),
            content: "x".into(),
            is_error,
        };
        let mut messages = turn(&[&[("shell", KO), ("shell", KO)]]);
        messages.push(Message {
            role: Role::Tool,
            content: vec![
                result("lost", false),
                ContentPart::Answer {
                    call_id: "0-0".into(),
                    ticket: 1,
                    bot: String::new(),
                    content: "done".into(),
                    is_error: false,
                    command: Some("true".into()),
                },
            ],
        });
        assert!(!due(&messages, 0, 10));
    }
}
