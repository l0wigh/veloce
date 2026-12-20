//! `ask_user`: the bot of a conversation asks the human a series of 1 to 5
//! questions and its turn ends. The human answers with `question.answer`, or
//! writes a message instead, and the series is then left without an answer.
//! Not a mode: nothing turns it on.
//!
//! No state of its own: the series is the call, its result and what follows in
//! the history (see [`find`]).

use std::collections::HashSet;

use serde_json::{Value, json};
use veloce_proto::{
    ContentPart, Message, Preset, Question, QuestionKind, QuestionOption, Reply, Role, ToolDef,
};

pub(crate) const ASK: &str = "ask_user";

pub const MAX_QUESTIONS: usize = 5;
pub const MAX_TITLE: usize = 300;
pub const MAX_HEADER: usize = 12;
pub const MAX_CONTEXT: usize = 4_000;
pub const MAX_LABEL: usize = 120;
pub const MAX_DESCRIPTION: usize = 400;
pub const MAX_PREVIEW: usize = 2_000;
pub const MAX_UNIT: usize = 20;
pub const MAX_PLACEHOLDER: usize = 200;
/// Longest reply of the human, in characters.
pub const MAX_REPLY: usize = 20_000;
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=8;

/// What the model reads once the questions are shown.
pub(crate) const SHOWN: &str =
    "Questions shown to the user. Stop here; their answers come as the next message.";

/// `ask_user`, offered to the bot of a conversation only. Short on purpose: it
/// is in every request.
pub(crate) fn def() -> ToolDef {
    ToolDef {
        name: ASK.into(),
        description: "Ask the user 1 to 5 questions when a decision is theirs (ambiguous \
                      choice, preference, risky action). Prefer it to questions in plain \
                      text. Not for \"shall I continue?\". Your turn ends here; answers come \
                      as their next message."
            .into(),
        schema: json!({"type": "object", "properties": {"questions": {
            "type": "array",
            "items": {"type": "object", "properties": {
                "title": {"type": "string", "description": "300 chars max"},
                "header": {"type": "string", "description": "12 chars max"},
                "context": {"type": "string", "description": "Markdown, may hold code"},
                "kind": {"type": "string", "enum": ["single", "multi", "confirm", "text", "number"]},
                "options": {"type": "array", "description": "2 to 8, single/multi",
                    "items": {"type": "object", "properties": {
                        "label": {"type": "string"},
                        "description": {"type": "string"},
                        "preview": {"type": "string", "description": "Markdown or code"},
                    }, "required": ["label"]}},
                "recommended": {"type": "string", "description": "option label, or yes/no"},
                "other": {"type": "boolean", "description": "free answer; default true"},
                "min": {"type": "number", "description": "multi: fewest; number: lowest"},
                "max": {"type": "number", "description": "multi: most; number: highest"},
                "unit": {"type": "string"},
                "long": {"type": "boolean", "description": "long text"},
                "default": {"type": "string", "description": "text or number"},
                "placeholder": {"type": "string"},
                "optional": {"type": "boolean", "description": "may be skipped"},
            }, "required": ["title", "kind"]},
        }}, "required": ["questions"]}),
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// A text, trimmed; `None` if absent, null or blank.
fn text(item: &Value, key: &str, max: usize, at: &str) -> Result<Option<String>, String> {
    let value = match item.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => s.trim(),
        Some(_) => return Err(format!("{at}: `{key}` must be a string")),
    };
    if chars(value) > max {
        return Err(format!(
            "{at}: `{key}` is too long ({max} characters at most)"
        ));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn flag(item: &Value, key: &str, at: &str) -> Result<Option<bool>, String> {
    match item.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{at}: `{key}` must be true or false")),
    }
}

/// A number, given as a number or as a string that holds one.
fn number(item: &Value, key: &str, at: &str) -> Result<Option<f64>, String> {
    let value = match item.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().replace(',', ".").parse().ok(),
        Some(_) => None,
    };
    match value {
        Some(v) if v.is_finite() => Ok(Some(v)),
        _ => Err(format!("{at}: `{key}` must be a number")),
    }
}

fn whole(value: f64) -> bool {
    value.fract() == 0.0
}

fn options(item: &Value, at: &str) -> Result<Vec<QuestionOption>, String> {
    let list = match item.get("options") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(format!("{at}: `options` must be a list")),
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (i, option) in list.iter().enumerate() {
        let at = format!("{at}, option {}", i + 1);
        // A bare string is a label.
        let option = match option {
            Value::String(label) => json!({"label": label}),
            other => other.clone(),
        };
        let label = text(&option, "label", MAX_LABEL, &at)?
            .ok_or_else(|| format!("{at}: `label` is required"))?;
        if !seen.insert(label.to_lowercase()) {
            return Err(format!(
                "{at}: the label \"{label}\" is used twice: labels must be unique"
            ));
        }
        out.push(QuestionOption {
            description: text(&option, "description", MAX_DESCRIPTION, &at)?,
            preview: text(&option, "preview", MAX_PREVIEW, &at)?,
            label,
        });
    }
    Ok(out)
}

fn question(item: &Value, n: usize) -> Result<Question, String> {
    let at = format!("question {n}");
    if !item.is_object() {
        return Err(format!("{at} must be an object"));
    }
    let title =
        text(item, "title", MAX_TITLE, &at)?.ok_or_else(|| format!("{at}: `title` is required"))?;
    let kind = match item.get("kind").and_then(Value::as_str).map(str::trim) {
        Some("single") => QuestionKind::Single,
        Some("multi") => QuestionKind::Multi,
        Some("confirm") => QuestionKind::Confirm,
        Some("text") => QuestionKind::Text,
        Some("number") => QuestionKind::Number,
        Some(other) => {
            return Err(format!(
                "{at}: unknown `kind` \"{other}\" (single, multi, confirm, text, number)"
            ));
        }
        None => return Err(format!("{at}: `kind` is required")),
    };
    let optional = flag(item, "optional", &at)?.unwrap_or(false);
    let listed = options(item, &at)?;
    let chosen = matches!(kind, QuestionKind::Single | QuestionKind::Multi);
    if chosen && !OPTIONS.contains(&listed.len()) {
        return Err(format!(
            "{at}: a `{}` question needs 2 to 8 options, got {}",
            kind_name(kind),
            listed.len()
        ));
    }
    if !chosen && !listed.is_empty() {
        return Err(format!(
            "{at}: `options` is only for `single` and `multi`, not for `{}`",
            kind_name(kind)
        ));
    }
    let mut q = Question {
        title,
        header: text(item, "header", MAX_HEADER, &at)?,
        context: text(item, "context", MAX_CONTEXT, &at)?,
        kind,
        options: listed,
        recommended: None,
        other: false,
        min: None,
        max: None,
        unit: None,
        long: false,
        default: None,
        placeholder: None,
        optional,
    };
    match kind {
        QuestionKind::Single | QuestionKind::Multi => {
            q.other = flag(item, "other", &at)?.unwrap_or(true);
            // A boolean where an option is meant is no advice: tolerated.
            let advice = match item.get("recommended") {
                Some(Value::Bool(_)) => None,
                _ => text(item, "recommended", MAX_LABEL, &at)?,
            };
            if let Some(label) = advice {
                let found = q
                    .options
                    .iter()
                    .find(|o| o.label.eq_ignore_ascii_case(&label) || o.label == label);
                match found {
                    Some(o) => q.recommended = Some(o.label.clone()),
                    None => {
                        return Err(format!(
                            "{at}: `recommended` \"{label}\" is not one of the options"
                        ));
                    }
                }
            }
            if kind == QuestionKind::Multi {
                let room = q.options.len() + usize::from(q.other);
                let min = number(item, "min", &at)?.unwrap_or(if optional { 0.0 } else { 1.0 });
                let max = number(item, "max", &at)?.unwrap_or(room as f64);
                if !whole(min) || !whole(max) || min < 0.0 {
                    return Err(format!(
                        "{at}: `min` and `max` are numbers of choices: whole, 0 or more"
                    ));
                }
                if min > max {
                    return Err(format!("{at}: `min` ({min}) is above `max` ({max})"));
                }
                if min > room as f64 {
                    return Err(format!(
                        "{at}: `min` ({min}) is more than the {room} choices offered"
                    ));
                }
                q.min = Some(min);
                q.max = Some(max.min(room as f64));
            }
        }
        QuestionKind::Confirm => {
            q.recommended = match item.get("recommended") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(yes)) => Some(yes_no(*yes)),
                Some(Value::String(s)) => match s.trim().to_lowercase().as_str() {
                    "yes" | "true" | "oui" => Some(yes_no(true)),
                    "no" | "false" | "non" => Some(yes_no(false)),
                    "" => None,
                    _ => return Err(format!("{at}: `recommended` of a `confirm` is yes or no")),
                },
                Some(_) => return Err(format!("{at}: `recommended` of a `confirm` is yes or no")),
            };
        }
        QuestionKind::Text => {
            q.long = flag(item, "long", &at)?.unwrap_or(false);
            q.default = text(item, "default", MAX_REPLY, &at)
                .or_else(|_| number(item, "default", &at).map(|n| n.map(|n| n.to_string())))?
                .map(Preset::Text);
            q.placeholder = text(item, "placeholder", MAX_PLACEHOLDER, &at)?;
        }
        QuestionKind::Number => {
            q.unit = text(item, "unit", MAX_UNIT, &at)?;
            q.min = number(item, "min", &at)?;
            q.max = number(item, "max", &at)?;
            if let (Some(min), Some(max)) = (q.min, q.max)
                && min > max
            {
                return Err(format!("{at}: `min` ({min}) is above `max` ({max})"));
            }
            q.default = number(item, "default", &at)?.map(Preset::Number);
            if let Some(Preset::Number(d)) = &q.default
                && (q.min.is_some_and(|m| *d < m) || q.max.is_some_and(|m| *d > m))
            {
                return Err(format!("{at}: `default` ({d}) is outside `min` and `max`"));
            }
            q.placeholder = text(item, "placeholder", MAX_PLACEHOLDER, &at)?;
        }
    }
    Ok(q)
}

fn yes_no(yes: bool) -> String {
    (if yes { "yes" } else { "no" }).into()
}

fn kind_name(kind: QuestionKind) -> &'static str {
    match kind {
        QuestionKind::Single => "single",
        QuestionKind::Multi => "multi",
        QuestionKind::Confirm => "confirm",
        QuestionKind::Text => "text",
        QuestionKind::Number => "number",
    }
}

/// The questions of a call, checked. What is useless for a kind is ignored;
/// what cannot be shown is refused, with the reason for the model.
pub fn parse(arguments: &Value) -> Result<Vec<Question>, String> {
    let list = arguments
        .get("questions")
        .and_then(Value::as_array)
        .ok_or("argument `questions` (a list of 1 to 5 questions) required")?;
    if list.is_empty() || list.len() > MAX_QUESTIONS {
        return Err(format!(
            "`questions` needs 1 to {MAX_QUESTIONS} questions, got {}",
            list.len()
        ));
    }
    list.iter()
        .enumerate()
        .map(|(i, item)| question(item, i + 1))
        .collect()
}

/// The replies against the questions. The server decides; an interface checks
/// the same things before sending.
pub fn check_replies(questions: &[Question], replies: &[Reply]) -> Result<(), String> {
    if questions.len() != replies.len() {
        return Err(format!(
            "{} replies for {} questions: one reply per question, in order",
            replies.len(),
            questions.len()
        ));
    }
    for (i, (q, reply)) in questions.iter().zip(replies).enumerate() {
        reply_ok(q, reply).map_err(|e| format!("question {}: {e}", i + 1))?;
    }
    Ok(())
}

fn reply_ok(q: &Question, reply: &Reply) -> Result<(), String> {
    let wrong = |expected: &str| format!("expected {expected}");
    match (q.kind, reply) {
        (_, Reply::Delegated) => Ok(()),
        (_, Reply::Skipped) if q.optional => Ok(()),
        (_, Reply::Skipped) => Err("this question is required: it cannot be skipped".into()),
        (QuestionKind::Single | QuestionKind::Multi, Reply::Choices { selected, other }) => {
            let other = other.as_deref().map(str::trim).filter(|o| !o.is_empty());
            if other.is_some() && !q.other {
                return Err("this question has no free answer".into());
            }
            if let Some(o) = other
                && chars(o) > MAX_REPLY
            {
                return Err("the free answer is too long".into());
            }
            let mut seen = HashSet::new();
            for label in selected {
                if !q.options.iter().any(|o| o.label == *label) {
                    return Err(format!("\"{label}\" is not one of the options"));
                }
                if !seen.insert(label) {
                    return Err(format!("\"{label}\" is chosen twice"));
                }
            }
            let count = selected.len() + usize::from(other.is_some());
            if q.kind == QuestionKind::Single {
                return match count {
                    1 => Ok(()),
                    0 if q.optional => Ok(()),
                    0 => Err("an option is required".into()),
                    _ => Err("only one option can be chosen".into()),
                };
            }
            let (min, max) = (q.min.unwrap_or(0.0), q.max.unwrap_or(f64::MAX));
            if (count as f64) < min || (count as f64) > max {
                return Err(format!(
                    "{count} choices given, from {min} to {max} expected"
                ));
            }
            Ok(())
        }
        (QuestionKind::Confirm, Reply::Confirm { .. }) => Ok(()),
        (QuestionKind::Text, Reply::Text { text }) => {
            if chars(text) > MAX_REPLY {
                Err(format!(
                    "the text is too long ({MAX_REPLY} characters at most)"
                ))
            } else if text.trim().is_empty() && !q.optional {
                Err("an answer is required".into())
            } else {
                Ok(())
            }
        }
        (QuestionKind::Number, Reply::Number { value }) => {
            if !value.is_finite() {
                return Err("the value is not a number".into());
            }
            match (q.min, q.max) {
                (Some(min), _) if *value < min => Err(format!("{value} is below {min}")),
                (_, Some(max)) if *value > max => Err(format!("{value} is above {max}")),
                _ => Ok(()),
            }
        }
        (QuestionKind::Single | QuestionKind::Multi, _) => Err(wrong("a choice")),
        (QuestionKind::Confirm, _) => Err(wrong("yes or no")),
        (QuestionKind::Text, _) => Err(wrong("a text")),
        (QuestionKind::Number, _) => Err(wrong("a number")),
    }
}

/// What the model reads of the replies: each question, then the reply.
pub fn readable(questions: &[Question], replies: &[Reply]) -> String {
    let mut out = String::from("Answers to your questions:");
    for (i, (q, reply)) in questions.iter().zip(replies).enumerate() {
        let said = match reply {
            Reply::Choices { selected, other } => {
                let mut all: Vec<String> = selected.clone();
                if let Some(o) = other.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
                    all.push(format!("other: {o}"));
                }
                if all.is_empty() {
                    "(no choice)".to_owned()
                } else {
                    all.join(", ")
                }
            }
            Reply::Text { text } if text.trim().is_empty() => "(empty)".to_owned(),
            Reply::Text { text } => text.trim().to_owned(),
            Reply::Number { value } => match &q.unit {
                Some(unit) => format!("{value} {unit}"),
                None => value.to_string(),
            },
            Reply::Confirm { yes } => yes_no(*yes),
            Reply::Skipped => "(skipped)".to_owned(),
            Reply::Delegated => {
                "(the user lets you decide: take the recommended choice if any)".to_owned()
            }
        };
        out.push_str(&format!("\n\n{}. {}\n{said}", i + 1, q.title));
    }
    out
}

/// Where a series stands, read from the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// No message of the human came after it.
    Pending,
    /// The next message of the human holds its replies.
    Answered,
    /// The next message of the human did not: the human wrote instead.
    Unanswered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub call_id: String,
    pub questions: Vec<Question>,
    pub standing: Standing,
}

/// Every series of the history, oldest first: a call to `ask_user` whose result
/// was not an error. A refused call is not a series.
pub fn series(history: &[Message]) -> Vec<Series> {
    let mut out = Vec::new();
    for (i, message) in history.iter().enumerate() {
        for part in &message.content {
            let ContentPart::ToolCall(call) = part else {
                continue;
            };
            if call.name != ASK || message.role != Role::Assistant {
                continue;
            }
            let result = history[i..].iter().position(|m| {
                m.content.iter().any(|p| {
                    matches!(p, ContentPart::ToolResult { call_id, is_error: false, .. }
                        if *call_id == call.id)
                })
            });
            let (Some(result), Ok(questions)) = (result, parse(&call.arguments)) else {
                continue;
            };
            let next = history[i + result + 1..]
                .iter()
                .find(|m| m.role == Role::User);
            let standing = match next {
                None => Standing::Pending,
                Some(m)
                    if m.content.iter().any(
                        |p| matches!(p, ContentPart::Replies { call_id, .. } if *call_id == call.id),
                    ) =>
                {
                    Standing::Answered
                }
                Some(_) => Standing::Unanswered,
            };
            out.push(Series {
                call_id: call.id.clone(),
                questions,
                standing,
            });
        }
    }
    out
}

/// The series with this id.
pub fn find(history: &[Message], call_id: &str) -> Option<Series> {
    series(history).into_iter().find(|s| s.call_id == call_id)
}

/// The series that waits for the human: the last one, if nothing came after.
pub fn pending(history: &[Message]) -> Option<Series> {
    series(history)
        .into_iter()
        .next_back()
        .filter(|s| s.standing == Standing::Pending)
}

#[cfg(test)]
mod tests {
    use veloce_proto::ToolCall;

    use super::*;

    fn one(extra: Value) -> Value {
        let mut q = json!({"title": "Which format?", "kind": "single",
            "options": [{"label": "CSV"}, {"label": "JSON"}]});
        for (k, v) in extra.as_object().unwrap() {
            q[k] = v.clone();
        }
        json!({"questions": [q]})
    }

    fn refused(arguments: Value, expect: &str) {
        let e = parse(&arguments).expect_err("should be refused");
        assert!(e.contains(expect), "`{e}` does not mention `{expect}`");
    }

    #[test]
    fn a_valid_series_is_normalized() {
        let q = parse(&one(json!({"recommended": "csv", "header": "Format",
            "context": "```yaml\na: 1\n```", "useless": 3, "unit": "x", "long": true})))
        .unwrap();
        let q = &q[0];
        assert_eq!(q.kind, QuestionKind::Single);
        // Found whatever its case, kept as written in the options.
        assert_eq!(q.recommended.as_deref(), Some("CSV"));
        assert!(q.other, "`other` is on by default");
        assert!(q.unit.is_none() && !q.long, "useless fields are ignored");
        assert_eq!(q.header.as_deref(), Some("Format"));
        let off = parse(&one(json!({"other": false}))).unwrap();
        assert!(!off[0].other);
    }

    #[test]
    fn every_kind_has_its_valid_form() {
        let all = json!({"questions": [
            {"title": "a", "kind": "multi", "options": ["x", "y", "z"], "min": 1, "max": 2},
            {"title": "b", "kind": "confirm", "recommended": true},
            {"title": "c", "kind": "text", "long": true, "placeholder": "p", "default": "d"},
            {"title": "d", "kind": "number", "min": 1, "max": 9, "unit": "kg", "default": "5"},
            {"title": "e", "kind": "text", "options": [], "optional": true},
        ]});
        let q = parse(&all).unwrap();
        assert_eq!((q[0].min, q[0].max), (Some(1.0), Some(2.0)));
        assert_eq!(q[1].recommended.as_deref(), Some("yes"));
        assert!(q[2].long && q[2].default == Some(Preset::Text("d".into())));
        assert_eq!(q[3].default, Some(Preset::Number(5.0)));
        assert!(q[4].optional);
        // Without bounds, a multi takes 1 to all the choices, free answer included.
        let multi = parse(&json!({"questions": [{"title": "a", "kind": "multi",
            "options": ["x", "y"]}]}))
        .unwrap();
        assert_eq!((multi[0].min, multi[0].max), (Some(1.0), Some(3.0)));
    }

    #[test]
    fn a_malformed_call_is_refused_with_its_reason() {
        refused(json!({}), "questions");
        refused(json!({"questions": []}), "1 to 5");
        refused(json!({"questions": vec![json!({}); 6]}), "1 to 5");
        refused(
            json!({"questions": [{"kind": "text"}]}),
            "`title` is required",
        );
        refused(
            json!({"questions": [{"title": "t", "kind": "radio"}]}),
            "unknown `kind`",
        );
        refused(json!({"questions": [{"title": "t"}]}), "`kind` is required");
        refused(one(json!({"title": "x".repeat(301)})), "too long");
        refused(
            one(json!({"header": "thirteen char"})),
            "`header` is too long",
        );
        refused(
            one(json!({"context": "x".repeat(4001)})),
            "`context` is too long",
        );
        refused(
            one(json!({"options": [{"label": "A"}, {"label": "a"}]})),
            "used twice",
        );
        refused(one(json!({"options": [{"label": "A"}]})), "2 to 8 options");
        refused(
            one(
                json!({"options": (0..9).map(|i| json!({"label": i.to_string()})).collect::<Vec<_>>()}),
            ),
            "2 to 8 options",
        );
        refused(one(json!({"recommended": "XML"})), "not one of the options");
        refused(
            json!({"questions": [{"title": "t", "kind": "text", "options": ["a", "b"]}]}),
            "only for `single` and `multi`",
        );
        refused(
            json!({"questions": [{"title": "t", "kind": "number", "min": 5, "max": 1}]}),
            "above `max`",
        );
        refused(
            json!({"questions": [{"title": "t", "kind": "multi", "options": ["a", "b"],
                "min": 3, "max": 2}]}),
            "above `max`",
        );
        refused(
            json!({"questions": [{"title": "t", "kind": "number", "min": 1, "max": 5, "default": 9}]}),
            "outside",
        );
        refused(
            json!({"questions": [{"title": "t", "kind": "confirm", "recommended": "maybe"}]}),
            "yes or no",
        );
    }

    /// Questions parsed one by one: the limit of five is of a call, not of a test.
    fn many(list: Value) -> Vec<Question> {
        let list = list["questions"].as_array().unwrap().clone();
        let questions = list.iter().enumerate();
        questions
            .map(|(i, q)| question(q, i + 1).unwrap())
            .collect()
    }

    fn multi() -> Question {
        parse(
            &json!({"questions": [{"title": "t", "kind": "multi", "options": ["a", "b", "c"],
            "min": 1, "max": 2}]}),
        )
        .unwrap()
        .remove(0)
    }

    fn pick(labels: &[&str], other: Option<&str>) -> Reply {
        Reply::Choices {
            selected: labels.iter().map(|l| (*l).to_owned()).collect(),
            other: other.map(str::to_owned),
        }
    }

    #[test]
    fn replies_are_checked_against_the_questions() {
        let qs = many(json!({"questions": [
            {"title": "s", "kind": "single", "options": ["a", "b"]},
            {"title": "m", "kind": "multi", "options": ["a", "b", "c"], "min": 1, "max": 2},
            {"title": "c", "kind": "confirm"},
            {"title": "t", "kind": "text"},
            {"title": "n", "kind": "number", "min": 1, "max": 10},
            {"title": "o", "kind": "text", "optional": true},
        ]}));
        let good = vec![
            pick(&["a"], None),
            pick(&["a"], Some("mine")),
            Reply::Confirm { yes: true },
            Reply::Text {
                text: "hello".into(),
            },
            Reply::Number { value: 10.0 },
            Reply::Skipped,
        ];
        assert_eq!(check_replies(&qs, &good), Ok(()));
        let bad = |i: usize, reply: Reply, expect: &str| {
            let mut r = good.clone();
            r[i] = reply;
            let e = check_replies(&qs, &r).expect_err("should be refused");
            assert!(
                e.contains(&format!("question {}", i + 1)) && e.contains(expect),
                "{e}"
            );
        };
        bad(0, pick(&["zzz"], None), "not one of the options");
        bad(0, pick(&["a", "b"], None), "only one");
        bad(0, pick(&[], None), "required");
        bad(0, pick(&[], Some("  ")), "required");
        bad(1, pick(&[], None), "0 choices");
        bad(1, pick(&["a", "b"], Some("x")), "3 choices");
        bad(1, pick(&["a", "a"], None), "twice");
        bad(2, Reply::Number { value: 1.0 }, "yes or no");
        bad(3, Reply::Text { text: "  ".into() }, "required");
        bad(4, Reply::Number { value: 11.0 }, "above 10");
        bad(4, Reply::Number { value: 0.5 }, "below 1");
        bad(4, Reply::Number { value: f64::NAN }, "not a number");
        bad(4, Reply::Text { text: "5".into() }, "a number");
        // Skipped only where the question is optional; delegated anywhere.
        bad(3, Reply::Skipped, "cannot be skipped");
        let mut r = good.clone();
        r[3] = Reply::Delegated;
        r[0] = Reply::Delegated;
        assert_eq!(check_replies(&qs, &r), Ok(()));
        assert!(
            check_replies(&qs, &good[..5])
                .unwrap_err()
                .contains("5 replies for 6")
        );
        // No free answer where `other` is off.
        let closed = parse(&one(json!({"other": false}))).unwrap();
        assert!(
            check_replies(&closed, &[pick(&[], Some("x"))])
                .unwrap_err()
                .contains("no free")
        );
        // A free answer counts for one choice.
        assert_eq!(
            check_replies(&[multi()], &[pick(&["a"], Some("x"))]),
            Ok(())
        );
        assert!(check_replies(&[multi()], &[pick(&["a", "b"], Some("x"))]).is_err());
    }

    #[test]
    fn the_model_reads_the_replies_as_text() {
        let qs = many(json!({"questions": [
            {"title": "Format?", "kind": "single", "options": ["CSV", "JSON"]},
            {"title": "Rows?", "kind": "number", "unit": "rows"},
            {"title": "Overwrite?", "kind": "confirm"},
            {"title": "Colors?", "kind": "multi", "options": ["a", "b"]},
            {"title": "Note?", "kind": "text", "optional": true},
            {"title": "Folder?", "kind": "text"},
        ]}));
        let replies = [
            pick(&["CSV"], None),
            Reply::Number { value: 50.0 },
            Reply::Confirm { yes: false },
            pick(&["a"], Some("teal")),
            Reply::Skipped,
            Reply::Delegated,
        ];
        assert_eq!(
            readable(&qs, &replies),
            "Answers to your questions:\n\n1. Format?\nCSV\n\n2. Rows?\n50 rows\n\n\
             3. Overwrite?\nno\n\n4. Colors?\na, other: teal\n\n5. Note?\n(skipped)\n\n\
             6. Folder?\n(the user lets you decide: take the recommended choice if any)"
        );
    }

    #[test]
    fn the_description_is_short() {
        let d = def();
        let size = d.description.len() + d.schema.to_string().len();
        // About four characters a token: well under 400.
        assert!(size / 4 < 400, "{} tokens", size / 4);
    }

    fn call(id: &str, args: Value) -> Message {
        Message {
            role: Role::Assistant,
            content: vec![ContentPart::ToolCall(ToolCall {
                id: id.into(),
                name: ASK.into(),
                arguments: args,
            })],
        }
    }

    fn result(id: &str, is_error: bool) -> Message {
        Message {
            role: Role::Tool,
            content: vec![ContentPart::ToolResult {
                call_id: id.into(),
                content: "x".into(),
                is_error,
            }],
        }
    }

    fn replies(id: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![ContentPart::Replies {
                call_id: id.into(),
                replies: vec![],
                text: String::new(),
            }],
        }
    }

    #[test]
    fn a_series_stands_pending_answered_or_unanswered() {
        let args = one(json!({}));
        let mut h = vec![Message::text(Role::User, "go"), call("c1", args.clone())];
        // No result yet, or an error: not a series.
        assert!(series(&h).is_empty());
        h.push(result("c1", true));
        assert!(series(&h).is_empty() && pending(&h).is_none());
        h.push(call("c2", args.clone()));
        h.push(result("c2", false));
        assert_eq!(pending(&h).unwrap().call_id, "c2");
        assert_eq!(find(&h, "c2").unwrap().standing, Standing::Pending);
        assert!(find(&h, "c1").is_none() && find(&h, "nope").is_none());
        // Answered by the next message of the human.
        let mut answered = h.clone();
        answered.push(replies("c2"));
        assert_eq!(find(&answered, "c2").unwrap().standing, Standing::Answered);
        assert!(pending(&answered).is_none());
        // A normal message instead: left without an answer.
        h.push(Message::text(Role::User, "never mind"));
        assert_eq!(find(&h, "c2").unwrap().standing, Standing::Unanswered);
        assert!(pending(&h).is_none());
        // Replies to another series do not answer this one.
        let mut other = vec![call("c3", args.clone()), result("c3", false), replies("c9")];
        assert_eq!(find(&other, "c3").unwrap().standing, Standing::Unanswered);
        other.push(call("c4", args));
        other.push(result("c4", false));
        assert_eq!(pending(&other).unwrap().call_id, "c4");
    }
}
