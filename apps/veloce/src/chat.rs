//! REPL: a plain client of the protocol.

use std::io::{BufRead, IsTerminal, Write};
use std::sync::Mutex;

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use veloce_core::{Handle, Session};
use veloce_i18n::t;
use veloce_proto::{Command, Effort, Envelope, Event};

use crate::setup::{Level, level_name, parse_reasoning};

/// Level chosen with `/reasoning`, sent with each message; kept when `/model`
/// or `/set` reopen the chat.
static REASONING: Mutex<Option<Effort>> = Mutex::new(None);

/// The `ask` call of the consulted bot that wrote last.
static SPEAKING: Mutex<Option<String>> = Mutex::new(None);

/// `/reasoning [level]`; `false` if the level does not exist.
fn reasoning(level: &str) -> bool {
    let mut chosen = REASONING.lock().unwrap_or_else(|e| e.into_inner());
    if !level.is_empty() {
        match parse_reasoning(level) {
            Ok(Level(level)) => *chosen = level,
            Err(message) => {
                eprintln!("{}", t!("app.chat.error", message = message));
                return false;
            }
        }
    }
    // `None` here leaves the level to the bot.
    eprintln!("{}", t!("app.chat.reasoning", level = level_name(*chosen)));
    true
}

/// Reads stdin in a separate thread so as never to block the runtime. A line is
/// only read when asked for, so that menus can have the terminal meanwhile.
struct Lines {
    ask: std::sync::mpsc::Sender<()>,
    lines: mpsc::Receiver<std::io::Result<String>>,
    asked: bool,
}

impl Lines {
    fn new() -> Self {
        let (ask, wanted) = std::sync::mpsc::channel();
        let (sender, lines) = mpsc::channel(1);
        std::thread::spawn(move || {
            while wanted.recv().is_ok() {
                let mut line = String::new();
                let read = std::io::stdin().lock().read_line(&mut line);
                let sent = match read {
                    Ok(0) => break,
                    Ok(_) => Ok(line),
                    Err(e) => Err(e),
                };
                if sender.blocking_send(sent).is_err() {
                    break;
                }
            }
        });
        Self {
            ask,
            lines,
            asked: false,
        }
    }

    /// Cancel safe: a line asked for and not received stays pending.
    async fn recv(&mut self) -> Option<std::io::Result<String>> {
        if !self.asked {
            self.asked = self.ask.send(()).is_ok();
        }
        let line = self.lines.recv().await;
        self.asked = false;
        line
    }
}

/// Why the chat stopped.
pub enum Exit {
    Quit,
    /// `/model`: choose another provider and model, then resume.
    Model,
    /// `/set`: the settings menu, then resume.
    Settings,
}

/// The line telling what goes on in the background.
fn sent(ticket: u32, bot: &str, command: Option<&str>) -> String {
    match command {
        Some(command) => {
            let command: String = command.chars().take(80).collect();
            t!(
                "app.chat.job_sent",
                ticket = ticket,
                command = sanitize(&command)
            )
        }
        None => t!("app.chat.ask_sent", ticket = ticket, bot = sanitize(bot)),
    }
}

/// Strips control characters: a model reply must not drive the terminal.
fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// A series of questions as numbered text. The human answers with a message.
fn questions_text(questions: &[veloce_proto::Question]) -> String {
    use veloce_proto::{Preset, QuestionKind};
    let mut out = format!(
        "\n{}\n",
        t!("app.chat.questions_title", n = questions.len())
    );
    for (i, q) in questions.iter().enumerate() {
        let optional = if q.optional {
            format!(" {}", t!("app.chat.question_optional"))
        } else {
            String::new()
        };
        out.push_str(&format!("\n{}. {}{optional}\n", i + 1, sanitize(&q.title)));
        if let Some(context) = &q.context {
            out.push_str(&format!(
                "   {}\n",
                sanitize(context).replace('\n', "\n   ")
            ));
        }
        for (n, o) in q.options.iter().enumerate() {
            let advised = q.recommended.as_deref() == Some(o.label.as_str());
            let mark = if advised {
                format!(" {}", t!("app.chat.question_recommended"))
            } else {
                String::new()
            };
            let note = o
                .description
                .as_deref()
                .map_or(String::new(), |d| format!(" — {}", sanitize(d)));
            out.push_str(&format!(
                "   {}) {}{mark}{note}\n",
                n + 1,
                sanitize(&o.label)
            ));
        }
        if q.other {
            out.push_str(&format!("   *) {}\n", t!("app.chat.question_other")));
        }
        let hint = match q.kind {
            QuestionKind::Single => None,
            QuestionKind::Multi => Some(t!(
                "app.chat.question_multi",
                min = q.min.unwrap_or(0.0),
                max = q.max.unwrap_or(0.0)
            )),
            QuestionKind::Confirm => {
                let advised = q.recommended.as_deref().map_or(String::new(), |r| {
                    format!(" ({r} {})", t!("app.chat.question_recommended"))
                });
                Some(format!("{}{advised}", t!("app.chat.question_confirm")))
            }
            QuestionKind::Text => Some(t!("app.chat.question_text")),
            QuestionKind::Number => {
                let unit = q.unit.as_deref().map_or(String::new(), |u| format!(" {u}"));
                let bounds = match (q.min, q.max) {
                    (Some(a), Some(b)) => format!(" ({a}–{b}{unit})"),
                    _ if !unit.is_empty() => format!(" ({})", unit.trim()),
                    _ => String::new(),
                };
                let default = match &q.default {
                    Some(Preset::Number(d)) => format!(" [{d}]"),
                    _ => String::new(),
                };
                Some(t!(
                    "app.chat.question_number",
                    bounds = format!("{bounds}{default}")
                ))
            }
        };
        if let Some(hint) = hint {
            out.push_str(&format!("   ({hint})\n"));
        }
    }
    out
}

fn render(event: &Event, conversation: Option<i64>, json: bool) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if json {
        let line = match conversation {
            Some(conversation) => serde_json::to_string(&Envelope {
                conversation,
                payload: event,
            })?,
            None => serde_json::to_string(event)?,
        };
        writeln!(out, "{line}")?;
    } else {
        match event {
            Event::MessageStart { bot, .. } => write!(out, "{bot}> ")?,
            Event::Delta { text, .. } => {
                // Bots in the background write meanwhile: start apart from them.
                let mut speaking = SPEAKING.lock().unwrap_or_else(|e| e.into_inner());
                if speaking.take().is_some() {
                    writeln!(out)?;
                }
                write!(out, "{}", sanitize(text))?
            }
            Event::AskSent {
                ticket,
                bot,
                command,
                ..
            } => writeln!(out, "  ↗ {}", sent(*ticket, bot, command.as_deref()))?,
            Event::AskAnswered {
                ticket,
                bot,
                is_error,
                command,
                ..
            } => {
                let mark = if *is_error { "✗" } else { "↙" };
                let done = match command {
                    Some(_) => t!("app.chat.job_done", ticket = ticket),
                    None => t!(
                        "app.chat.ask_answered",
                        ticket = ticket,
                        bot = sanitize(bot)
                    ),
                };
                writeln!(out, "\n  {mark} {done}")?
            }
            Event::ToolCallRequested { call, .. } => {
                let args: String = call.arguments.to_string().chars().take(120).collect();
                writeln!(out, "\n  · {} {}", sanitize(&call.name), sanitize(&args))?;
            }
            Event::ReasoningDelta { .. } => {}
            Event::ToolResult {
                content, is_error, ..
            } => {
                if *is_error {
                    let first = content.lines().next().unwrap_or_default();
                    writeln!(out, "  ✗ {}", sanitize(first))?;
                }
            }
            Event::PermissionAsked {
                summary, reason, ..
            } => writeln!(out, "  ? {} [{reason}]", sanitize(summary))?,
            Event::Judged {
                allowed, reason, ..
            } => writeln!(
                out,
                "  ⚖ {} — {}",
                t!("app.chat.judge", verdict = verdict(*allowed)),
                sanitize(reason)
            )?,
            Event::MessageEnd {
                usage,
                cost_usd,
                cost_partial,
                ..
            } => {
                writeln!(out)?;
                if usage.output_tokens > 0 {
                    let mut line = t!(
                        "app.chat.usage",
                        input = usage.input_tokens,
                        cached = usage.cache_read_tokens,
                        output = usage.output_tokens
                    );
                    if let Some(cost) = cost_usd {
                        line.push(' ');
                        line.push_str(&spent(*cost, *cost_partial));
                    }
                    eprintln!("{line}");
                }
            }
            Event::Cancelled { .. } => writeln!(out, " {}", t!("app.chat.cancelled"))?,
            Event::Passed { .. } => writeln!(out, " {}", t!("app.chat.passed"))?,
            // What was typed is already on screen.
            Event::Idle | Event::Absorbed { .. } => {}
            Event::Delegated {
                call_id,
                bot,
                event,
                ..
            } => {
                let bot = sanitize(bot);
                let mut speaking = SPEAKING.lock().unwrap_or_else(|e| e.into_inner());
                match event.as_ref() {
                    Event::ToolCallRequested { call, .. } => {
                        let args: String = call.arguments.to_string().chars().take(120).collect();
                        writeln!(
                            out,
                            "\n    {bot} · {} {}",
                            sanitize(&call.name),
                            sanitize(&args)
                        )?;
                    }
                    Event::PermissionAsked {
                        summary, reason, ..
                    } => writeln!(out, "    {bot} ? {} [{reason}]", sanitize(summary))?,
                    Event::Delta { text, .. } => {
                        // Bots answering at once: say who goes on.
                        if speaking.is_some() && *speaking != *call_id {
                            write!(out, "\n    {bot}: ")?;
                        }
                        write!(out, "{}", sanitize(text))?
                    }
                    Event::Judged {
                        allowed, reason, ..
                    } => {
                        let verdict = verdict(*allowed);
                        writeln!(out, "    {bot} ⚖ {verdict} — {}", sanitize(reason))?
                    }
                    Event::MessageStart { .. } => {
                        writeln!(out, "  → {}", t!("app.chat.working", bot = bot))?
                    }
                    Event::MessageEnd { .. } => {
                        writeln!(out, "\n  ← {}", t!("app.chat.done", bot = bot))?
                    }
                    Event::ToolResult {
                        content, is_error, ..
                    } if *is_error => {
                        let first = content.lines().next().unwrap_or_default();
                        writeln!(out, "    {bot} ✗ {}", sanitize(first))?;
                    }
                    Event::Error { message } => writeln!(out, "    {bot} ✗ {}", sanitize(message))?,
                    Event::AskSent {
                        ticket,
                        bot: to,
                        command,
                        ..
                    } => {
                        let sent = sent(*ticket, to, command.as_deref());
                        writeln!(out, "    {bot} ↗ {sent}")?
                    }
                    _ => {}
                }
                let silent = matches!(
                    event.as_ref(),
                    Event::ReasoningDelta { .. } | Event::ToolResult { .. }
                );
                if matches!(event.as_ref(), Event::MessageEnd { .. }) {
                    *speaking = None;
                } else if !silent {
                    speaking.clone_from(call_id);
                }
            }
            // Shown by the web interface only.
            Event::FilesChanged { .. } => {}
            Event::Compacting { .. } => {}
            // The plan is the business of the web interface; the result of
            // `present_plan` is shown as any other.
            // The goal mode is for the web interface.
            Event::Plan { .. } | Event::Goal { .. } | Event::Nudged { .. } => {}
            // The questions of `ask_user`, as text: the answer is a message.
            Event::Questions { questions, .. } => write!(out, "{}", questions_text(questions))?,
            Event::Compacted { messages, .. } => {
                writeln!(out, "{}", t!("app.chat.compacted", messages = messages))?
            }
            Event::UserMessage { text, .. } => writeln!(out, "> {}", sanitize(text))?,
            Event::Learned { summary, .. } => writeln!(
                out,
                "\n  ✎ {}",
                t!("app.chat.learned", summary = sanitize(summary))
            )?,
            Event::Warning { message } => {
                eprintln!("{}", t!("app.chat.warning", message = sanitize(message)))
            }
            Event::Error { message } => {
                writeln!(out)?;
                eprintln!("{}", t!("app.chat.error", message = sanitize(message)));
            }
        }
    }
    out.flush()?;
    Ok(())
}

/// Written as in `veloce usage`.
fn spent(cost: f64, partial: bool) -> String {
    let cost = format!("{cost:.4}");
    if partial {
        t!("app.chat.cost_partial", cost = cost)
    } else {
        format!("${cost}")
    }
}

fn verdict(allowed: bool) -> String {
    if allowed {
        t!("app.chat.allowed")
    } else {
        t!("app.chat.your_call")
    }
}

/// The permission request of an event, even one coming from a consulted bot.
fn asked(event: &Event) -> Option<&str> {
    match event {
        Event::PermissionAsked { call_id, .. } => Some(call_id),
        Event::Delegated { event, .. } => asked(event),
        _ => None,
    }
}

/// Asks for the human's approval. With no human at the terminal, it is a no.
async fn answer(
    commands: &mpsc::Sender<Command>,
    lines: &mut Lines,
    call_id: &str,
    interactive: bool,
) -> Result<()> {
    let mut allow = false;
    if interactive {
        print!("    {} ", t!("app.chat.allow"));
        std::io::stdout().flush()?;
        tokio::select! {
            line = lines.recv() => if let Some(line) = line {
                allow = crate::is_yes(line?.trim());
            },
            _ = tokio::signal::ctrl_c() => commands.send(Command::Cancel).await?,
        }
    }
    let call_id = call_id.to_owned();
    commands
        .send(Command::Permission { call_id, allow })
        .await?;
    Ok(())
}

/// Room: the task, then, in `join` mode, messages at any time.
pub async fn room(handle: Handle, task: Option<String>, join: bool, json: bool) -> Result<()> {
    let Handle {
        commands,
        mut events,
    } = handle;
    let interactive = join && std::io::stdin().is_terminal() && !json;
    let mut lines = Lines::new();
    let (mut open, mut failed, mut busy) = (join, false, false);
    if let Some(text) = task {
        commands
            .send(Command::SendMessage {
                attachments: Vec::new(),
                text,
                reasoning: None,
            })
            .await?;
        busy = true;
    } else if interactive {
        println!("{}", t!("app.chat.join_hint"));
    }

    while open || busy {
        tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { bail!(t!("app.chat.room_stopped")) };
                render(&event, None, json)?;
                failed |= matches!(event, Event::Error { .. });
                if event == Event::Idle {
                    busy = false;
                }
                if let Some(call_id) = asked(&event) {
                    answer(&commands, &mut lines, call_id, interactive).await?;
                }
            }
            line = lines.recv(), if open => match line.transpose()?.map(|l| l.trim().to_owned()) {
                None => open = false,
                Some(text) if text == "/quit" || text == "/exit" => break,
                Some(text) if text.is_empty() => {}
                Some(text) => {
                    commands.send(Command::SendMessage {
                        attachments: Vec::new(),
                    text,
                    reasoning: None,
                }).await?;
                    busy = true;
                }
            },
            _ = tokio::signal::ctrl_c() => {
                if !busy {
                    break;
                }
                commands.send(Command::Cancel).await?;
            }
        }
    }
    if failed && !interactive {
        bail!(t!("app.chat.turn_failed"));
    }
    Ok(())
}

pub async fn run(session: Session, conversation: i64, json: bool) -> Result<Exit> {
    let Handle {
        commands,
        mut events,
    } = session.spawn();
    let interactive = std::io::stdin().is_terminal() && !json;
    let mut lines = Lines::new();
    let mut failed = false;

    loop {
        if interactive {
            print!("> ");
            std::io::stdout().flush()?;
        }
        let line = tokio::select! {
            line = lines.recv() => line,
            _ = tokio::signal::ctrl_c() => None,
        };
        let Some(line) = line else { break };
        let text = line?.trim().to_owned();
        match text.as_str() {
            "" => continue,
            "/quit" | "/exit" => break,
            "/model" if interactive => return Ok(Exit::Model),
            "/set" if interactive => return Ok(Exit::Settings),
            "/help" if interactive => {
                println!("{}", t!("app.chat.commands"));
                continue;
            }
            _ => {}
        }
        let mut words = text.split_whitespace();
        if words.next() == Some("/reasoning") {
            failed |= !reasoning(&words.collect::<Vec<_>>().join(" "));
            continue;
        }
        let reasoning = *REASONING.lock().unwrap_or_else(|e| e.into_inner());
        commands
            .send(Command::SendMessage {
                attachments: Vec::new(),
                text,
                reasoning,
            })
            .await?;

        loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { bail!(t!("app.chat.session_stopped")) };
                    render(&event, Some(conversation), json)?;
                    if let Some(call_id) = asked(&event) {
                        answer(&commands, &mut lines, call_id, interactive).await?;
                    }
                    failed |= matches!(event, Event::Error { .. });
                    if event.ends_turn() {
                        break;
                    }
                }
                _ = tokio::signal::ctrl_c() => commands.send(Command::Cancel).await?,
            }
        }
    }

    // In script mode, an error must give a non-zero exit code.
    if failed && !interactive {
        bail!(t!("app.chat.turn_failed"));
    }
    Ok(Exit::Quit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_series_is_numbered_text_to_answer_with_a_message() {
        let questions = veloce_core::questions::parse(&json!({"questions": [
            {"title": "Which format?", "kind": "single", "recommended": "JSON",
             "options": [{"label": "CSV", "description": "for Excel"}, {"label": "JSON"}]},
            {"title": "Colours?", "kind": "multi", "options": ["a", "b"], "optional": true},
            {"title": "Rows?", "kind": "number", "unit": "rows", "min": 1, "max": 9, "default": 5},
        ]}))
        .unwrap();
        let text = veloce_i18n::in_english(|| questions_text(&questions));
        for line in [
            "3 question(s) for you",
            "1. Which format?\n",
            "   1) CSV — for Excel\n",
            "   2) JSON (recommended)\n",
            "   *) or your own answer\n",
            "2. Colours? (optional)\n",
            "(several choices, from 0 to 3)",
            "(a number (1–9 rows) [5])",
        ] {
            assert!(text.contains(line), "`{line}` is not in:\n{text}");
        }
    }
}
