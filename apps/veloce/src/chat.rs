//! REPL : un simple client du protocole.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use veloce_core::{Handle, Session};
use veloce_proto::{Command, Event};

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

fn render(event: &Event, json: bool) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if json {
        writeln!(out, "{}", serde_json::to_string(event)?)?;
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
            Event::Error { message } => {
                writeln!(out)?;
                eprintln!("erreur : {}", sanitize(message));
            }
        }
    }
    out.flush()?;
    Ok(())
}

pub async fn run(session: Session, json: bool) -> Result<()> {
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
                    render(&event, json)?;
                    if let Event::PermissionAsked { call_id, .. } = &event {
                        // Sans humain devant le terminal, la réponse est toujours non.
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
                        let call_id = call_id.clone();
                        commands.send(Command::Permission { call_id, allow }).await?;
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
