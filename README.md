# veloce

Your own AI bots, running on your computer or your server, used from a browser, a phone or the
terminal. One binary for Linux: nothing else to install.

*Vos propres bots IA, sur votre ordinateur ou votre serveur, utilisables depuis un navigateur, un
téléphone ou le terminal. Guide pas à pas en français : [docs/VPS.md](docs/VPS.md).*

## Install

```sh
curl -fsSL https://github.com/L0Wigh/veloce/releases/latest/download/install.sh | sh -s -- --service
```

`--service` keeps the web interface running in the background. Then:

- **On this computer:** the browser opens by itself (later: `veloce open`), and an assistant helps
  you connect your AI and create your first bot.
- **On a server (VPS), to use it from your phone or computer:**

  ```sh
  veloce web caddy --domain yourname.duckdns.org   # or `web nginx`; follow what it prints
  veloce pair                                      # scan the QR code
  ```

  Full guide: [docs/VPS.md](docs/VPS.md).

For the terminal only, leave `--service` out: you get two example bots and `veloce chat`.

## What it does

- Bots with their own model, personality and tools, which can talk to each other.
- They read, write and run commands **as your user**, and ask you before anything risky. The
  only real barrier is the operating system: for untrusted content, run veloce in a container or
  a VM.
- Reasoning level (off to max) per bot, per conversation or per message.
- Each browser or phone is paired once, and can be revoked.

Local voice engines: TinyASR by Telegram (Apache 2.0, with Silero VAD, MIT), Whisper (whisper.cpp, MIT) and Pocket TTS and its voices by Kyutai (CC BY 4.0).

Reference (commands, files, security): [docs/llm/veloce.md](docs/llm/veloce.md). Protocol:
[docs/PROTOCOL.md](docs/PROTOCOL.md).

## Build from source

Needs Rust and [bun](https://bun.sh).

```sh
(cd apps/ui && bun install && bun run build)   # first: the web interface is embedded
cargo build --release
```

Without the first step the binary still builds, with a placeholder page instead of the
interface. Releases are made by `scripts/release.sh`, which refuses to do that. Tests:
`cargo test --workspace`, `cd apps/ui && bun run test`, `scripts/test-install.sh`.
