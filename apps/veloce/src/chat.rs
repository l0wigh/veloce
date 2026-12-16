//! REPL : un simple client du protocole.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use veloce_core::{Handle, Session};
use veloce_proto::{Command, Envelope, Event};

/// Lit stdin dans un thread à part pour ne jamais bloquer le runtime.
fn stdin_lines() -> mpsc::Receiver<std::io::Result<String>> {
    let (tx, rx) = mpsc::channel(1);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    rx
}

/// Retire les caractères de contrôle : une réponse de modèle ne doit pas piloter le terminal.
fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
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
            Event::Delta { text, .. } => write!(out, "{}", sanitize(text))?,
            Event::ToolCallRequested { call, .. } => {
                let args: String = call.arguments.to_string().chars().take(120).collect();
                writeln!(out, "\n  · {} {}", sanitize(&call.name), sanitize(&args))?;
            }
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
            } => {
                let verdict = if *allowed {
                    "autorisé"
                } else {
                    "à vous de voir"
                };
                writeln!(out, "  ⚖ juge : {verdict} — {}", sanitize(reason))?
            }
            Event::MessageEnd { usage, .. } => {
                writeln!(out)?;
                if usage.output_tokens > 0 {
                    eprintln!(
                        "[{} tokens en entrée ({} en cache), {} en sortie]",
                        usage.input_tokens, usage.cache_read_tokens, usage.output_tokens
                    );
                }
            }
            Event::Cancelled { .. } => writeln!(out, " [interrompu]")?,
            Event::Passed { .. } => writeln!(out, " (passe)")?,
            Event::Idle => {}
            Event::Delegated { bot, event, .. } => {
                let bot = sanitize(bot);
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
                    Event::Delta { text, .. } => write!(out, "{}", sanitize(text))?,
                    Event::Judged {
                        allowed, reason, ..
                    } => {
                        let verdict = if *allowed {
                            "autorisé"
                        } else {
                            "à vous de voir"
                        };
                        writeln!(out, "    {bot} ⚖ {verdict} — {}", sanitize(reason))?
                    }
                    Event::MessageStart { .. } => writeln!(out, "  → {bot} travaille")?,
                    Event::MessageEnd { .. } => writeln!(out, "\n  ← {bot} a fini")?,
                    Event::ToolResult {
                        content, is_error, ..
                    } if *is_error => {
                        let first = content.lines().next().unwrap_or_default();
                        writeln!(out, "    {bot} ✗ {}", sanitize(first))?;
                    }
                    Event::Error { message } => writeln!(out, "    {bot} ✗ {}", sanitize(message))?,
                    _ => {}
                }
            }
            Event::Compacted { messages, .. } => {
                writeln!(out, "(historique compacté : {messages} messages)")?
            }
            Event::UserMessage { text } => writeln!(out, "> {}", sanitize(text))?,
            Event::Learned { summary, .. } => {
                writeln!(out, "\n  ✎ retenu : {}", sanitize(summary))?
            }
            Event::Warning { message } => eprintln!("attention : {}", sanitize(message)),
            Event::Error { message } => {
                writeln!(out)?;
                eprintln!("erreur : {}", sanitize(message));
            }
        }
    }
    out.flush()?;
    Ok(())
}

/// La demande de permission d'un événement, même venue d'un bot sollicité.
fn asked(event: &Event) -> Option<&str> {
    match event {
        Event::PermissionAsked { call_id, .. } => Some(call_id),
        Event::Delegated { event, .. } => asked(event),
        _ => None,
    }
}

/// Demande l'accord de l'humain. Sans humain devant le terminal, c'est non.
async fn answer(
    commands: &mpsc::Sender<Command>,
    lines: &mut mpsc::Receiver<std::io::Result<String>>,
    call_id: &str,
    interactive: bool,
) -> Result<()> {
    let mut allow = false;
    if interactive {
        print!("    autoriser ? [o/N] ");
        std::io::stdout().flush()?;
        tokio::select! {
            line = lines.recv() => if let Some(line) = line {
                allow = matches!(line?.trim(), "o" | "oui" | "y" | "yes");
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

/// Salon : la tâche, puis, en mode `join`, les interventions à tout moment.
pub async fn room(handle: Handle, task: Option<String>, join: bool, json: bool) -> Result<()> {
    let Handle {
        commands,
        mut events,
    } = handle;
    let interactive = join && std::io::stdin().is_terminal() && !json;
    let mut lines = stdin_lines();
    let (mut open, mut failed, mut busy) = (join, false, false);
    if let Some(text) = task {
        commands.send(Command::SendMessage { text }).await?;
        busy = true;
    } else if interactive {
        println!("Écris un message. Ctrl-C met en pause, /quit sort.");
    }

    while open || busy {
        tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { bail!("le salon s'est arrêté") };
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
                    commands.send(Command::SendMessage { text }).await?;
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
        bail!("au moins un tour a échoué");
    }
    Ok(())
}

pub async fn run(session: Session, conversation: i64, json: bool) -> Result<()> {
    let Handle {
        commands,
        mut events,
    } = session.spawn();
    let interactive = std::io::stdin().is_terminal() && !json;
    let mut lines = stdin_lines();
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
            _ => {}
        }
        commands.send(Command::SendMessage { text }).await?;

        loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { bail!("la session s'est arrêtée") };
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

    // En mode script, une erreur doit donner un code de sortie non nul.
    if failed && !interactive {
        bail!("au moins un tour a échoué");
    }
    Ok(())
}
