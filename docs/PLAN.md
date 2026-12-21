# Veloce — multi-bot AI harness plan (v0.1 CLI)

## Context
We want to build the core of a bot system, with no graphical interface for now.
- The core contains no interface: every interface (CLI today, then TUI, web, desktop, mobile) plugs into it through a single protocol.
- Bots are the only actors. Humans are participants in conversations, not a separate “assistant” mode.
- Conversations between bots come first, with no limit by default.
- The context sent to the model stays minimal, to use few tokens.
- Memory is simple at first, but pluggable: a generic interface will later allow plugging in systems such as Otcho or Mnemosyne.
- Bots improve themselves through local (per project) and global skills.
- There is a flexible but safe auto mode for commands and tool calls.
- Context is compacted without loss.

Choices already made: core in **Rust**. “Fast update” means **automatic update of the binary** + **hot reload of config, bots and skills**. v0.1 covers the 4 blocks: multi-bot, tools and auto mode, memory and compaction, skills and self-improvement.

The `/home/debian/veloce` folder is empty: we start from scratch.

## Performance goals (non-negotiable)
- Cold start < 15 ms, single binary < 15 MB, idle RAM < 30 MB.
- Harness overhead < 1 ms per turn (network excluded). End-to-end streaming.
- Base system prompt < 400 tokens. Tools and skills are described with one line each, and the full content is loaded only on demand.

## Architecture

```
            ┌──────────── interfaces (thin clients) ──────┐
            │ CLI (v0.1) │ TUI ratatui │ Web/Tauri 2 (desktop+mobile, same UI) │
            └──────────────┬──────────────────────────────┘
                 Veloce protocol (JSON-RPC 2.0 + event stream)
                 transport: in-process (channel) | stdio | WebSocket
            ┌──────────────┴──────────────────────────────┐
            │                 veloce-core                  │
            │  Actor runtime (tokio): 1 bot = 1 actor      │
            │  Rooms / message bus / scheduler             │
            ├──────┬────────┬─────────┬────────┬──────────┤
            │provid│ tools +│ memory  │context │ skills   │
            │ ers  │ policy │ (trait) │+compact│ +reflect │
            └──────┴────────┴─────────┴────────┴──────────┘
                     storage: SQLite (WAL + FTS5), TOML/MD config
```

### Cargo workspace (`/home/debian/veloce/`)
| Crate | Role |
|---|---|
| `crates/veloce-proto` | Protocol types (commands, events, `BotSpec`, `Message`). serde. No heavy dependency: it is the contract shared by all interfaces, and the TS types for web/Tauri can be generated with `ts-rs`. |
| `crates/veloce-core` | Runtime: bot actors, rooms, event bus, turn scheduler, agentic loop (model → tools → model). |
| `crates/veloce-providers` | `Provider` trait + the implementations below. Unified internal format: messages, tool calls, streaming, usage. |
| `crates/veloce-tools` | `Tool` trait + built-in tools + MCP client (later). |
| `crates/veloce-policy` | Permission engine of the auto mode, checkpoints. |
| `crates/veloce-memory` | `MemoryStore` trait + default SQLite/FTS5 backend. |
| `crates/veloce-context` | Building the minimal context + compaction. |
| `crates/veloce-skills` | Skill loading, index, versions, reflection. |
| `crates/veloce-store` | Shared SQLite: raw transcripts, events, memory, versions. |
| `apps/veloce` | Single binary: CLI (clap) + `veloce serve` + `veloce update`. |
| later: `apps/tui`, `apps/ui` (a single web front end for web, Tauri desktop and Tauri mobile) | |

**Why interfaces will be easy to add:** the core only emits events (`MessageDelta`, `ToolCallRequested`, `PermissionAsked`, `BotCreated`, …) and receives commands. The v0.1 CLI already goes through this protocol, over an in-process transport. Each new interface is therefore just a client.

### Data layout
- Global `~/.veloce/`: `config.toml` (providers, keys through environment variables or keyring), `bots/*.toml`, `personas/*.md`, `skills/<name>/SKILL.md`, `veloce.db`.
- Project `<repo>/.veloce/`: `bots/`, `skills/`, `policy.toml`, shared project `memory`. The project overrides the global level.

## The functional blocks

### 1. Providers (inference)
- **OpenAI-compatible** (`/chat/completions`). A single adapter covers OpenAI, OpenRouter, Groq, Mistral, DeepSeek, Together, Ollama, vLLM, LM Studio and llama.cpp.
- **Anthropic Messages** (native, for prompt caching through `cache_control`).
- **Gemini** (native).
- **OpenAI Responses API** as an option.
- Function calls (tool calling) are normalized, streaming goes through SSE, and we keep count of the tokens actually consumed (through `usage`).
- Retries with backoff, rate limit per provider.
- Per-bot routing: a main model + an optional “light model” for compaction, reflection and classification.
- **Stable prefix order** (system → tools → skills index → pinned memory → history) to get the most out of the prompt cache.

### 2. Bots, personalities, bot creation
- `BotSpec` (TOML):
  - `name`, `provider/model`, `persona` (short md file);
  - `tools` (allowed list), `policy` (profile);
  - `memory` (scopes: personal, team, project), `skills`;
  - `can_create_bots`, `parent`.
- Hot reload: a `notify` watcher on `bots/`, `personas/` and `skills/`. Actors receive their new spec without restarting.
- Creation tools: `bot_create`, `bot_configure`, `bot_list`, `bot_retire`.
- Safety rule: **a bot cannot create a bot more powerful than itself**. The child's tools, policy and memory scopes are a subset of the parent's.

### 3. Conversations between bots (central point)
- **Rooms**: persistent rooms with participants (bots and humans). DM messages between two bots are a private room.
- Each bot is a tokio actor with a mailbox. Messages go through the bus and are streamed to the other participants.
- Speaking strategies, configurable per room:
  - `mention`: a bot answers if it is @mentioned;
  - `round_robin`;
  - `free`: each bot decides to answer or to pass, through a cheap `pass` tool;
  - `orchestrated`: a lead bot hands out the floor.
- Tools: `send(room|bot, msg)` (asynchronous) and `ask(bot, question)` (waits for the answer, useful for delegation).
- **No limit on exchanges by default.** Optional safeguards, disabled by default: token or cost budget per room, detection of repetitive loops, manual pause (`veloce room pause`).
- Each bot sees the room from its own view. Its context holds its own full turns and a **summary or excerpt** of the others, rather than everyone's whole raw history.

### 4. Tools + “flexible but safe” auto mode
- Minimal built-in tools:
  - files: `read`, `write`, `edit`, `glob`, `grep`;
  - commands: `shell`;
  - web: `http_fetch` (Markdown, private addresses refused) and `web_search` (Exa, DuckDuckGo as fallback);
  - memory: `memory_*`;
  - skills: `skill_load`, `skill_write`;
  - bots and messages: `bot_*`, `send`, `ask`;
  - history: `recall`.
- The policy engine evaluates each call → **allow / ask / deny**:
  1. Declarative rules (`policy.toml`), with patterns on the tool, command and path.
  2. Built-in risk classification.
     - Read only: auto.
     - Write inside the workspace: auto + checkpoint.
     - Network, deletion, leaving the workspace, `sudo`, secrets: ask or deny.
  3. Optional: a light LLM classifier for ambiguous cases.
- `ask` in bot-only mode: the request goes up to a **supervisor bot** or to the human queue (`PermissionAsked` event). Without an answer, it is a refusal with a reason, and the bot adapts.
- **Security model** (as Hermes Agent): the operating system is the only real barrier (run Veloce in a container or a VM, at the user's choice). Rules, the judge and the refusal of secret files prevent accidents only. API keys are removed from the environment of shell commands.
- **Checkpoints**: snapshot of files before writing and `veloce undo`. This is what makes auto mode acceptable.
- Profiles: `strict`, `auto` (default), `yolo` (explicit).

### 5. Memory (basic, pluggable)
- `MemoryStore` trait: `put`, `search(query, scope, k)`, `get`, `forget`, `list`.
- Scopes: `bot:<id>` (personal), `team:<id>` / `project` (shared), `global`.
- Default backend: SQLite + FTS5 (BM25). No embeddings in v0.1, but a hook is planned to add them.
- Later adapters (Otcho, Mnemosyne, MCP or HTTP) implement this same trait.
- **Nothing is injected in bulk**: only a few “pinned” memories are injected (< 150 tokens), then `memory_search` is available on demand.

### 6. Minimal context + lossless compaction
- **Complete raw archive** in SQLite: all messages and tool results, with an id. Nothing is ever deleted, hence “lossless”.
- The window sent to the model holds:
  - a structured summary: facts, decisions, open tasks, files touched, and the **ids of the source messages**;
  - the last N turns in full.
- Trigger: the window reaches about 70% of its size (configurable). Compaction is **incremental**: we summarize the last block and merge it into the existing summary, instead of summarizing everything every time. It goes through the light model.
- Early pruning: old tool results are replaced by a stub `[tool_result #id, 3.2k tokens — recall(id)]`.
- `recall(id|query)` tool: the bot can always find the exact detail in the archive.

### 7. Skills + self-improvement
- Format: `SKILL.md` with a frontmatter (`name`, `description`, `scope`, `version`), compatible with the Agent Skills standard for interoperability.
- Progressive loading:
  - in the context, only the index (name + 1 line per skill);
  - the full content through `skill_load`.
- Locations: project `.veloce/skills/` (takes priority) and global `~/.veloce/skills/`.
- **Reflection**: at the end of a task or of an exchange between bots (or every N interactions), the light model produces proposals: new skill, fix to a skill, or fact to memorize.
  - Project skills: applied automatically.
  - Global skills: applied automatically under the `auto` profile, otherwise submitted for validation.
- Every change is **versioned** (history in SQLite, `veloce skill diff` and `veloce skill rollback`). Hot reload spreads the new version to all bots.

### 8. Update
- `veloce update`:
  - GitHub releases are signed (minisign);
  - the binary is downloaded and its signature verified;
  - it is replaced atomically (`self-replace`);
  - in `serve` mode, the daemon restarts cleanly and the clients reconnect. The state is in SQLite, so the restart is almost instantaneous.
- Background check for a new version (can be disabled). `stable` or `nightly` channel.

## v0.1 CLI (commands)
- `veloce init`
- `veloce bot new|list|edit|rm`
- `veloce chat <bot>`
- `veloce room new <name> --bots a,b,c --mode free`
- `veloce room join <name>`: live stream, and one can step in.
- `veloce room run <name> --task "…"`: without a human.
- `veloce skill list|show|diff|rollback`
- `veloce memory search|list`
- `veloce undo`
- `veloce serve`
- `veloce update`
- `veloce docs`: documentation meant for models (`docs/LLM.md`)
- `veloce conv [rm <id>]`, `veloce clean`
- `veloce export <file> [--bots a,b [--level bot|memoire|complet]]`, `veloce import <file> [--folder <folder>]`
- Colored streaming output, with the name of each bot. `--json` produces the raw event stream, which allows testing and scripting.

## Implementation milestones
1. **M0 — Skeleton**: workspace, `veloce-proto`, TOML config, streaming OpenAI-compat + Anthropic provider, `veloce chat` with one bot. A **MockProvider** is used for tests.
2. **M1 — Tools + policy**: agentic loop, built-in tools, policy engine, checkpoints/undo.
3. **M2 — Multi-bot**: actors, rooms, speaking strategies, `send`/`ask`, `bot_create` with restricted inheritance, bot hot reload.
4. **M3 — Memory + compaction**: SQLite/FTS5 store, scopes, archive, incremental compaction, `recall`.
5. **M4 — Skills + reflection**: index, `skill_load`/`skill_write`, versions, reflection loop, hot reload.
6. **M5 — Serve + update**: WebSocket and stdio transport, `veloce serve`, signed auto-update, Gemini.
7. **M6 — Data**: real deletion of conversations and bots, reset, backup/restore, bot packs.
8. **M7 — Help for models**: built-in `veloce-*` skills for all bots, `docs/LLM.md`.
9. **After v0.1**: TUI ratatui, common Tauri 2 web UI (desktop + mobile), MCP client, memory adapters (Otcho, Mnemosyne), embeddings, scheduled triggers (cron, webhooks).

Main dependencies:
- runtime and network: `tokio`, `reqwest` (rustls), `eventsource-stream`;
- serialization and config: `serde`, `toml`;
- storage: `rusqlite` (bundled, FTS5);
- files and CLI: `notify`, `clap`;
- observability: `tracing`;
- protocol and UI: `ts-rs`, `tokio-tungstenite`;
- update: `self-replace`, `minisign-verify`;

## Points you may have forgotten (to settle together)
- **Cost and token tracking** per bot and per room. It is essential since there is no limit on exchanges.
- **Autonomous triggers**: cron, webhooks, files. Should they start a conversation between bots without a human?
- **Identity and rights** per bot: which secrets, tools and paths does each bot have access to?
- **Observability**: traces of each turn (`tracing` + export), replay of a room.
- **Multimodal** (images, audio), which will matter for mobile.
- **Export/import** of bots and bot teams, as shareable “packs”.
- **Multi-machine**: bots spread over several daemons? Outside v0.1, but the protocol allows it.

## Immediate execution (this session)
1. `git init` in `/home/debian/veloce`, then write this plan in **`docs/PLAN.md`**. It is the reference document, versioned with the code.
2. Create **`docs/PROGRESS.md`**, the progress log. A dated entry is added **after each completed step**: what was done, the files touched, how it is verified (command + result), the problems met and the next step. A short summary is also given in the chat at each step.
3. Save this preference in memory: a progress report at each advance.
4. **M0 only**, in substeps, with an entry in PROGRESS each time:
   1. Cargo workspace:
      - root `Cargo.toml`;
      - release profile (`lto="fat"`, `codegen-units=1`, `strip=true`, `panic="abort"`);
      - the crates `veloce-proto`, `veloce-core`, `veloce-providers` and `apps/veloce`.
      - The other crates are created later, at the milestone that needs them.
   2. `veloce-proto`: `Message`, `Role`, `ContentPart`, `ToolCall`, `BotSpec`, `Event` (`MessageStart`, `Delta`, `MessageEnd{usage}`, `Error`) and `Command`.
   3. Config:
      - `~/.veloce/config.toml` (providers: `kind`, `base_url`, `api_key_env`);
      - `bots/*.toml` + `personas/*.md`;
      - merge with `<project>/.veloce/`.
   4. `veloce-providers`:
      - `Provider` trait (`stream(req) -> Stream<Event>`);
      - `OpenAiCompat` (SSE `/chat/completions`);
      - `Anthropic` (SSE `/v1/messages`, `cache_control` on the system prefix);
      - `MockProvider` (scripted answers).
   5. `veloce-core`:
      - `Session`, which builds the minimal context (persona + history) and relays events through a `tokio::mpsc` channel;
      - an in-process transport, which makes the CLI go through the protocol from the start.
   6. `apps/veloce` (clap):
      - `veloce init` creates the directory tree and an example bot;
      - `veloce bot list`;
      - `veloce chat <bot>`: streaming REPL, and `--json` to get the raw event stream.
   7. Tests and measurements:
      - unit tests with the Mock (SSE parsing of both formats, config merge, session);
      - `cargo build --release`;
      - measure binary size and startup time.
   - Milestone M0 is done when `veloce chat` streams a real answer from at least one provider. This needs an API key or a local Ollama; otherwise, we validate with the Mock and a test SSE server.

## Verification
- `cargo test --workspace`. Scenario tests run with the MockProvider (scripted answers):
  - two bots exchanging 200 turns with no limit;
  - `bot_create` refused on privilege escalation;
  - compaction followed by `recall`, which retrieves an exact detail from an old turn;
  - policy matrix (allow/ask/deny) over a set of commands;
  - hot reload of a persona during a room;
  - rollback of a skill.
- Benchmarks:
  - `hyperfine 'veloce --version'` and the startup of `veloce chat`, to meet the < 15 ms goal;
  - `criterion` on context building;
  - release binary size (`lto`, `strip`, `opt-level=3`, `codegen-units=1`).
- Manual real tests: `veloce room run` with 3 bots on local Ollama, then on Anthropic and OpenRouter, checking the tokens consumed and the cache hits.
- Update: publish a test release and run `veloce update`. We check the signature, the atomic replacement and the reconnection of clients in serve mode.
