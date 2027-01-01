# Veloce — progress log

One entry per completed step. Reference plan: [PLAN.md](PLAN.md).

## 2026-12-16 — Initialization
- **Done:** git repository, `docs/PLAN.md`, this log.
- **Finding:** no API key or Ollama on the machine. M0 will be validated with the Mock provider and a fake local SSE server.
- **Next:** M0.1, Cargo workspace.

> Entries M0.1 to M0.7 were written together, at the end of the milestone, and not after each substep.

## 2026-12-16 — M0.1 Cargo workspace
- **Done:** crates `veloce-proto`, `veloce-providers`, `veloce-core` and binary `apps/veloce`. Optimized release profile.
- **Verified:** `cargo build` without errors.

## 2026-12-16 — M0.2 Protocol
- **Done:** `Message`, `ContentPart`, `ToolCall`, `BotSpec`, `Usage`, `Command` (`SendMessage`, `Cancel`), `Event` (`MessageStart`, `Delta`, `MessageEnd`, `Cancelled`, `Error`).
- **File:** `crates/veloce-proto/src/lib.rs`.

## 2026-12-16 — M0.3 Configuration
- **Done:** global + project config (bots, personas), `VELOCE_HOME` to change the directory.
- **Deviation from the plan (security):** providers are read **only** from the global config, so that a cloned repository cannot redirect an API key.
- **File:** `crates/veloce-core/src/config.rs`.
- **Verified:** tests of merging and of a persona outside the directory.

## 2026-12-16 — M0.4 Providers
- **Done:** OpenAI-compatible, Anthropic, Mock. Truncated streams and HTTP errors are reported.
- **Deviations from the plan:** the trait returns `Chunk`s (the core turns them into `Event`s). Anthropic caching on the system prompt **and** the last message, because a minimal prompt is too short to be cached on its own.
- **Problem solved:** `ring` (lighter TLS) is deprecated for lack of post-quantum support; back to `aws-lc-rs`.
- **Verified:** tests against a fake local SSE server.

## 2026-12-16 — M0.5 Session and in-process transport
- **Done:** `Session` driven by `Command`/`Event` over `tokio::mpsc`, interruption of a turn.
- **File:** `crates/veloce-core/src/session.rs`.
- **Verified:** history and cancellation tests.

## 2026-12-16 — M0.6 CLI
- **Done:** `veloce init`, `veloce bot list`, `veloce chat <bot>` (`--json`, Ctrl-C). Control characters in answers are filtered.
- **Verified:** real trial with the `echo` bot (text and JSON modes).

## 2026-12-16 — M0.7 Tests and measurements
- **Verified:** `cargo test`: 8 passed, 0 failed. `cargo clippy --all-targets -- -D warnings`: clean.

| Measurement (release, this machine) | Result | Goal |
|---|---|---|
| Binary size | 5.5 MB | < 15 MB |
| `--version` (median, 50 runs) | 1.2 ms | < 15 ms |
| One full `chat echo` turn | 1.7 ms | < 15 ms at startup |
| Idle RAM | 3.7 MB | < 30 MB |

- **Not verified:** no real answer from a model (no key and no Ollama). An invalid key sent to Anthropic does give a 401. Ctrl-C from the keyboard was not tried by hand.
- **Known limits:** no retries, no tool calls, no memory between two runs (planned for M1 to M3).
- **Next:** validate with a real provider to close M0, then M1 (tools + policy).

## 2026-12-16 — First commit
- **Done:** initial commit with the plan, this log and the M0 code.
- **Next:** unchanged (trial with a real provider, then M1).

## 2026-12-16 — Preparing the trial with OpenCode Go
- **Finding:** OpenCode Go requires a User-Agent specific to the client and a conversation identifier in `x-opencode-session`.
- **Done:** `veloce/<version>` User-Agent on requests; `session_header` option for providers of type `openai`.
- **Verified:** `cargo test` and `cargo clippy` without errors; headers received by a fake local server, identifier identical over two turns.
- **Not verified:** real call to OpenCode Go (key to be provided).
- **Next:** real trial to close M0, then M1.

## 2026-12-16 — M0 validated with a real model
- **Verified:** `veloce chat go` (OpenCode Go, `deepseek-v4.1-flash`), trial run by the user: answer received, 56 input tokens (0 cached), 5 output.
- **Next:** M1 (tools + policy).

> Entries M1.1 to M1.4 were written together, at the end of the milestone.

## 2026-12-16 — M1.1 Tool calls in the protocol and the providers
- **Done:** `ToolDef`, model reasoning (sent back during a turn with tools), `ToolCallRequested`, `PermissionAsked`, `ToolResult` events, `Permission` command. OpenAI-compatible and Anthropic assemble the calls received in fragments.
- **Verified:** 6 provider tests.

## 2026-12-16 — M1.2 Policy, checkpoints, sandbox (`veloce-policy`)
- **Done:** allow / ask / deny decisions, `strict`, `auto`, `yolo` profiles, `policy.toml` rules, `veloce undo`, bubblewrap sandbox (home directory hidden, secrets masked, environment variables removed, network cut unless approved).
- **Security:** a project can only add restrictions (`allow` rules ignored, `yolo` brought back to `auto`).
- **Deviations from the plan:** no landlock (bubblewrap only); no LLM classifier (optional in the plan). Under `auto`, only a short list of read commands goes through without asking, because `undo` does not cover shell writes.

## 2026-12-16 — M1.3 Tools (`veloce-tools`)
- **Done:** `read`, `write`, `edit`, `glob`, `grep`, `shell`, `http_fetch`. No tool by default: each bot lists them in `tools`.

## 2026-12-16 — M1.4 Agentic loop and CLI
- **Done:** model → tools → model loop (50 steps at most), consistent history after interruption, `[o/N]` prompt (automatic refusal without a terminal), `--profile`, `veloce undo`.
- **Verified:** `cargo test`: 16 passed, 0 failed; clippy clean; full CLI scenario against a fake server (write, sandboxed read, `rm` refused, `undo`).
- **Measurements (release):** binary 7.3 MB (< 15 MB), `--version` under the 15 ms goal.
- **Not verified:** tool calls with a real model; typing `o/N` on the keyboard; `cargo` run in the sandbox; idle RAM not measured again.
- **Limits:** `undo` does not cover the shell; an approved command has network access and can write in the project; secrets are recognized by their name; checkpoints are not purged; no retries.
- **Next:** real trial of the tools, then M2 (multi-bot).

## 2026-12-16 — First real trial of the tools
- **Verified (user's trial, `deepseek-v4.1-flash`):** `write`, then two commands approved from the keyboard; 2693 input tokens (1536 cached), 360 output.
- **Problems:** the model introduced itself as Claude; `ls` on the project folder with an absolute path asked for approval.
- **Done:** the system prompt names the model; absolute paths located inside the project are accepted for read commands.
- **Verified:** `cargo test` and clippy without errors; fix not retried with the real model.
- **Next:** M2 (multi-bot).

> Entries M2.1 to M2.3 were written together, at the end of the milestone.

## 2026-12-16 — M2.1 Reusable agent
- **Done:** a bot's loop moves from `session.rs` to `agent.rs`, shared by sessions and rooms.

## 2026-12-16 — M2.2 Tools between bots (`team.rs`)
- **Done:** `ask`, `send`, `pass`, `bot_create`, `bot_list`, `bot_retire`; hot reload.
- **Security:** a child never has more tools or rights than its parent; a bot consulted through `ask` is limited to those of the caller, and its permission requests are refused; 3 levels of `ask` at most.

## 2026-12-16 — M2.3 Rooms
- **Done:** `mention`, `round_robin`, `free`, `orchestrated` modes; `veloce room new|run|join`; `--max-turns` (disabled by default); Ctrl-C pauses.
- **Verified:** `cargo test`: 25 passed (including 200 turns with no limit, escalation refused, persona reloaded); clippy clean; CLI tried with the mock provider. Binary: 7.4 MB.
- **Deviations from the plan:** a single speaker at a time instead of one tokio actor per bot; reload by re-reading before each turn instead of a `notify` watcher; `ask` opens a fresh conversation; no `bot_configure`, no `veloce bot new|edit|rm`, no supervisor bot, no budget and no loop detection.
- **Limits:** a room's history is not kept between two runs (M3); a bot can influence a more powerful one through its messages in a room; each bot receives the others' messages in full (summaries planned for M3).
- **Not verified:** room with a real model; typing in during a turn.
- **Next:** real trial, then M3 (memory + compaction).

## 2026-12-16 — First real room
- **Verified (user's trial):** two `deepseek-v4.1-flash` bots exchange; typing in was taken into account.
- **Problem:** the bots wrote “pass” as text instead of calling the tool, which restarted them until `--max-turns`.
- **Done:** a written “pass” counts as passing; room instruction made clearer; the `ask` tool lists the available bots.
- **Verified:** `cargo test` and clippy without errors; fix not retried with the real model.
- **Priority stated by the user:** the main use is `veloce chat` with one bot that consults others as needed; rooms are a bonus.

## 2026-12-16 — Consultation between bots validated
- **Verified (user's trial):** in `veloce chat go`, the bot reads the project, consults `critique` through `ask`, then answers taking the critique into account: 5079 input tokens (2816 cached), 1769 output.
- **Next:** commit M2, then M3 (memory + compaction).

> Entries M3.1 to M3.3 were written together, at the end of the milestone.

## 2026-12-16 — M3.1 Storage (`veloce-memory`)
- **Done:** SQLite (WAL, FTS5) in `~/.veloce/veloce.db` (mode 600): message archive, summaries, memories; `MemoryStore` trait.

## 2026-12-16 — M3.2 Context (`context.rs`)
- **Done:** conversation resumed per bot and per folder (`--new` to start over); pruning of large old tool results; incremental compaction at 70% of `context_window` (64,000 by default), with an optional `light_model`; `recall` tool.

## 2026-12-16 — M3.3 Bot memory
- **Done:** `memory_save`, `memory_search`, `memory_forget` (enabled by `"memory"` in `tools`), `me`, `project`, `global` scopes, pinned memories (600 characters at most); `veloce memory list|search|forget`.
- **Security:** writing a `global` memory asks for approval; `recall` is limited to the bot's own conversation.
- **Verified:** `cargo test`: 31 passed, 0 failed; clippy clean; resuming and `--new` tried with the mock provider.
- **Measurements (release):** binary 9.7 MB (< 15 MB), `chat` startup 8.7 ms with the database (< 15 ms).
- **Deviations from the plan:** no `veloce-store` or `veloce-context` crates (a module is enough); no `team:` scope; context size estimated at 4 bytes per token.
- **Limits:** a room's transcript is not replayed (each bot keeps its view); two simultaneous sessions of the same bot in the same folder mix up their conversation (since fixed: a conversation opens only once, see "Conversations independent of the folder"); the quality of summaries is not checked.
- **Not verified:** memory and compaction with a real model.
- **Next:** real trial, then M4 (skills + reflection).

## 2026-12-16 — Conversations independent of the folder
- **User's request:** the goal is a system with a GUI; conversations must not be tied to a folder.
- **Done:** conversations with a number, bot, title and optional folder; `Conversation` and `Envelope` in the protocol (`--json` carries the number); `veloce conv`, `chat --conv N|--new|--no-folder`; a conversation opens only once (lock); migration of the M3 conversations.
- **Without a folder:** no file or shell tools (`http_fetch`, `ask` and `memory` remain); no `project` memories.
- **Verified:** `cargo test`: 34 passed, 0 failed; clippy clean; commands tried with the mock provider on a database in the old format.
- **Still to do:** `veloce serve` (M5) so that several windows share a conversation.

## 2026-12-16 — Delegation from a lead to other bots
- **User's request:** drive from a lead dev some bots that regularly work in the same folder.
- **Done:** `chat --folder` and `room --folder`; a consulted bot works in the conversation's folder, keeps the memory of previous requests, shows its tool calls (`Delegated` event) and passes its permission requests to the human; `veloce undo` reverts the whole turn, delegations included. Replaces the automatic refusal planned in M2.
- **Unchanged:** a consulted bot never has more tools or a freer profile than the caller.
- **Verified:** `cargo test`: 35 passed, 0 failed; clippy clean.
- **Not verified:** delegation with a real model.
- **Limits:** bots work one after the other, not in parallel; an interrupted delegation is not kept in memory by the consulted bot (its files remain).

## 2026-12-16 — Delegation validated with a real model
- **Verified (user's trial, `lead` and `dev`, `deepseek-v4.1-flash`):** `lead` delegates, `dev` writes `tri.py` and its tests in the given folder, `lead` reviews and reruns the tests; 24150 input tokens (15104 cached), 3711 output.
- **Finding:** six permission requests for this small task, mostly chained commands starting with `cd <folder> &&`.
- **Next:** decide on an autonomy level for the shell, commit M3, then M4.

> Entries M4.1 and M4.2 were written together, at the end of the milestone.

## 2026-12-16 — M4.1 Skills
- **Done:** `SKILL.md` (global `~/.veloce/skills`, project `<folder>/.veloce/skills`, which takes priority); one-line index per skill in the prompt; `skill_load` and `skill_write` tools (enabled by `"skills"`); versions in the database; `veloce skill list|show|diff|rollback`; reload at the next turn.
- **Security:** neither reading nor writing through a symbolic link; `strict` asks for approval.

## 2026-12-16 — M4.2 Reflection
- **Done:** every `reflect_every` messages (10 by default, 0 to disable), the `light_model` rereads the latest exchanges, without the tool results, and can call `skill_write` or `memory_save` under the same policy. Active for any bot that has `skills` or `memory`.
- **Verified:** `cargo test`: 38 passed, 0 failed; clippy clean.
- **Deviations from the plan:** a module in `veloce-core` instead of a crate; reflection over the course of messages only, no end-of-task detection and none at the end of a room.
- **Limits:** under `auto`, a global skill applies without approval (as planned) and then guides all bots; bots consulted through `ask` count their own messages; no `veloce skill rm` (delete the folder by hand).
- **Not verified:** skills and reflection with a real model.
- **Next:** real trial, then M5 (serve + update).

> Entries M5.1 to M5.3 were written together, at the end of the milestone.

## 2026-12-16 — M5.1 Gemini provider
- **Done:** `kind = "gemini"`: streaming, tool calls, reasoning signatures sent back.
- **Not verified:** no real call. The documentation consulted only partly covers the `generateContent` format (returning tool results, signatures); tested against a fake server only.

## 2026-12-16 — M5.2 `veloce serve`
- **Done:** `hub.rs` (shared conversations), JSON-RPC over WebSocket and stdio; protocol described in [PROTOCOL.md](PROTOCOL.md).
- **Security:** local listening by default, 256-bit token (mode 600), messages limited to 1 MB.
- **Verified:** fake token refused; two clients on the same conversation.

## 2026-12-16 — M5.3 `veloce update`
- **Done:** minisign-signed binary, version and target in the signed comment (no rollback), in-place replacement; `--check`.
- **Verified:** `cargo test`: 42 passed, 0 failed; clippy clean; binary 10.3 MB.
- **Not verified:** real replacement of the binary (no release published).
- **Deviations from the plan:** no background check, no `nightly` channel, no automatic restart of `serve`.
- **Left for v0.1:** provider retries and rate limits; `bot new|edit|rm` and `bot_configure`; landlock; release repository and signing key.

## 2026-12-16 — v0.1 additions
- **Done:** retries (429 and 5xx, 4 attempts, `retry-after`) and `requests_per_minute` per provider; `veloce bot new|edit|rm` and `bot_configure` tool; landlock fallback when bubblewrap is missing; `scripts/release.sh` (builds and signs, publishes nothing).
- **Fixed:** with `VELOCE_HOME` set, `~/.veloce` was taken for a project's config.
- **Verified:** `cargo test`: 45 passed, 0 failed; clippy clean; binary 10.4 MB; `bot` commands tried.
- **Not verified:** `requests_per_minute` (no test); `scripts/release.sh` (minisign and key to be provided).
- **Left:** publish a first version (address and key to be chosen); real trials of Anthropic, Gemini, `serve` with an interface and `update`.

## 2026-12-16 — M6: deletion, clean, export
- **Done:** `veloce conv rm`; `veloce bot rm` with or without the data (and removal from rooms); `veloce clean`; `veloce export` / `import` (full backup or bot pack with `--bots`); `conversation.delete` and `bot.delete` in `serve`, `closed` notification.
- **Choices:** real erasure (`secure_delete`, `VACUUM`, truncated journal); restore only on an installation with no conversation and no memory; a pack brings neither config nor policy, and its bots lose `yolo` and bot creation.
- **Verified:** `cargo test` (including absence of the erased text in the database files, export → clean → import round trip, booby-trapped pack); clippy clean; commands tried in a temporary `VELOCE_HOME`.
- **Limits:** the backup is not encrypted; project `.veloce/` directories are neither exported nor erased; a file import interrupted midway (disk full) stays partial.
- **Not verified:** deletion from a real WebSocket client; restore on another machine.

## 2026-12-16 — M6: pack levels
- **Done:** `export --bots … --level bot|memoire|complet`; import of a pack into an installation in use, conversations and messages renumbered; `import --folder`.
- **Choices:** the original folder of a pack's conversations is never taken over; memories are shown before confirmation; a bot already present is skipped along with its data.
- **Limits:** `complet` does not carry what a bot retained while being consulted in other bots' conversations, nor in rooms.

## 2026-12-16 — M7: built-in skills and documentation for models
- **Done:** `veloce-basics`, `veloce-team`, `veloce-memory`, embedded, indexed in every bot's prompt; `skill_load` always provided; `docs/LLM.md` and `veloce docs`.
- **Choices:** `veloce-*` names reserved; without the `skills` tool, a bot only reads the built-in ones.
- **Fixed:** a new test ran endlessly (two mock bots in `free` mode with no cap) and exhausted memory; the room is capped at one turn.
- **Verified:** 56 tests (one fails if a command or a tool is not documented), clippy clean, `skill list|show|rollback` and `docs` in a temporary `VELOCE_HOME`.
- **Limits:** a model without tool support now receives `skill_load` and may refuse the request.
- **Not verified:** the effect of the skills on a real model.

## 2026-12-16 — Default folder and `smart` profile
- **Done:** without a folder, a conversation works in `default_folder` (`~/veloce-work`) and keeps its tools; `veloce conv folder`, `conversation.set_folder`; `smart` profile with a judge (`judge_model` per bot), `judged` event.
- **Choices:** the judge allows or passes the question to the human, never refuses; `ask` rules, git/`.veloce` writes and arguments over 16 KB are not submitted to it; a project bot or a bot from a pack cannot be `smart`.
- **Verified:** `cargo test`, clippy clean; TUI against a fake model: judge that allows and that hesitates, default folder, `/cd`.
- **Limits:** the quality of verdicts depends on the chosen model and has not been put to the test; a judge can be fooled by the arguments it reads; verdicts are not kept in the history.
- **Not verified:** a real judge model.
- **Afterwards:** `smart` became the default profile (bots without `policy`, `bot new`, `init`); project and pack bots stay in `auto`. Built-in skill `veloce-docs` (the full docs, without a shell); `veloce-basics` fixed for the default folder.

## 2026-12-16 — English everywhere, with translations
- **Done:** code, comments, messages and docs are in English. New crate `veloce-i18n`: embedded English and French, extra languages from `<veloce dir>/locales/<lang>.toml`, `veloce lang list|template`. Language from `VELOCE_LANG`, else `lang` in config.toml, else the system locale. The temporary TUI is in English too.
- **Rule:** what a model reads (prompts, built-in skills, tool descriptions and results) is never translated. `serve` always speaks English.
- **Changed:** `clean` asks for the word of the active language (`erase` in English); pack levels are `memory` and `full` (old French names still accepted).
- **Limits:** clap's own headings stay in English; the TUI was not tried against a live `serve`.

## 2026-12-16 — Installation
- **Done:** `veloce init --provider --model --yes`; `<veloce dir>/env` (mode 600) loaded at startup; `veloce service install|uninstall|status`; `veloce doctor [--json]`; `veloce uninstall [--purge]`; `veloce login claude`; `scripts/release.sh` (draft GitHub release, `--publish`, `--no-upload`), `scripts/install.sh.in` and `scripts/test-install.sh`.
- **Done:** provider `claude-code`, which drives the installed `claude` program with its own sign-in (veloce never reads a token); API key variables are hidden from it.
- **Fixed:** a shell command in a workspace containing the veloce directory (e.g. the home folder) could read it inside bubblewrap.
- **Limit:** without bubblewrap (landlock only), an approved shell command can read any file, `<veloce dir>/env` included.
- **Verified:** 88 tests, clippy clean, install tests with `sh` and `dash`, init/service/doctor/uninstall in a temporary HOME with a fake `systemctl`; two real turns through `claude-code` on haiku.
- **Not verified:** a real release (no GitHub repository, no minisign key yet), real minisign, a real systemd, aarch64, a signed-in `doctor` check.

## 2026-12-16 — Veloce tools for claude-code bots, and review fixes
- **Done:** bots on `claude-code` use veloce's tools through `veloce mcp-bridge` (hidden), with the same policy, permissions and events; `claude` runs nothing itself.
- **Fixed after two reviews:** a turn could hang about 30 minutes, or keep a truncated answer, after a failed stream; `uninstall --purge` erased foreign files in the veloce directory; uninstalling a second copy removed the first one's service; a fresh install exited 1 for lack of a key; `service install` did not warn about keys missing from `env` nor detect a service that keeps failing; `update` could install a binary that does not start.
- **Verified:** 96 tests, clippy clean, install tests; a real haiku turn reading and writing files, and a refused write under `strict` (before the review fixes).
- **Not verified:** `smart` judge and `ask` with claude-code; approvals lasting several minutes; older Claude Code versions.

## 2026-12-16 — Providers and bots from the command line
- **Done:** built-in providers (anthropic, claude-code, gemini, ollama, openai, openrouter) usable by every bot without any config; `veloce provider list|models|key|add|remove`; `bot new` asks for provider then model (listed by the provider), `bot model`, `bot set` (options or menu), `bot show`; `init` asks them in a terminal; `/model` and `/set` in a chat; `veloce chat` without a name offers the bots; `bot_create` and `bot_configure` accept a provider.
- **Changed:** a bot created on the command line gets the usual tools by default (`--tools none` for none).
- **Verified:** 97 tests, clippy clean; interactive flows in a pseudo-terminal against a fake OpenAI-compatible server.
- **Not verified:** model listing against the real Anthropic, Gemini, OpenAI and OpenRouter APIs. The `claude-code` list is fixed in the code.

## 2026-12-16 — First release, v0.1.0
- **Done:** repository `l0wigh/veloce` public; releases built statically with musl; v0.1.0 published (x86_64 only), signed with minisign.
- **Verified:** signature and checksum of the uploaded files; the real `curl … | sh` in a temporary HOME, then `update --check`, `provider list` and `uninstall --purge`.
- **Not verified:** `--service` against a real systemd; another distribution; a real `veloce update` to a newer version.

## 2026-12-16 — Built-in OpenCode providers
- **Done:** `opencode` (Zen) and `opencode-go` built-in providers, with `OPENCODE_API_KEY` and `x-opencode-session`; added to `init` (default model `deepseek-v4.1-flash`, config and `env` templates), `--provider` help (English and French) and `docs/LLM.md`.
- **Verified:** 98 tests, clippy and fmt clean; the session header and `veloce/<version>` User-Agent received by a fake local server.
- **Not verified:** real chat call to OpenCode (no key).
- **Limits:** on `opencode` (Zen), Claude models (Anthropic API format) and GPT models (`/responses`) do not work through the OpenAI format; only the other models are usable. Defect fixed on 2026-12-16: the session identifier is now per conversation (see that entry).

## 2026-12-16 — Claude and GPT models on OpenCode Zen
- **Done:** provider kind `opencode-zen`, used by the built-in `opencode` and by the `init` template: `claude-*` goes to `{base}/messages` (existing Anthropic adapter), `gpt-*` to `{base}/responses` (new adapter), the others to `/chat/completions`. A separate kind leaves every other provider unchanged.
- **Verified:** 102 tests, clippy and fmt clean; path, headers, text, tool call and usage of the three routes against a fake local server.
- **Not verified:** no real call to OpenCode (no key): that `{base}/messages` and `{base}/responses` exist under `/inference/v1`, that `/messages` accepts `x-api-key`, and the exact events streamed.
- **Limits:** reasoning of `gpt-*` models is neither shown nor sent back between tool calls. `requests_per_minute` applies to each of the three endpoints separately. A `[providers.opencode]` with `kind = "openai"` (written by an earlier `init`) keeps the old behaviour.

## 2026-12-16 — Consumption recording (cost tracking, step A)
- **Done:** table `usage`, one row per model call (`reply`, `compact`, `judge`, `reflect`) with turn (checkpoint id), bot, provider, model, conversation, room, caller and token counts; written as soon as the usage is received, a failed write only warns. Created on existing 0.1.0 databases. Deleting a conversation or a bot's data keeps the figures (`conversation` becomes NULL); `clean` erases them; backups carry them in an optional field, packs do not. `cost_microusd` stays NULL until step B.
- **Verified:** 109 tests, clippy and fmt clean; migration, simple turn, `ask` (no double counting), the four purposes, room, deletion, `clean`, restore, failed write. One insert, release build: 0.52 ms on average on the ext4 disk (p99 1.3 ms, max 5.2 ms), 0.02 ms on tmpfs.
- **Not verified:** no real provider call; concurrent processes writing.
- **Limits:** a turn with several model calls can spend more than 1 ms writing. No row for a cancelled or failed call, nor for a compaction that returns an empty summary; a judge that reports no tokens gets no row. A backup that contains figures cannot be read by 0.1.0.
- **Backlog:** spending cap per room or conversation (postponed after 0.2.0; it must be able to stop a running `ask` chain).
- **Backlog:** usage write cost. One commit per model call (0.52 ms average, up to 5.2 ms on ext4), so a turn with many tool calls exceeds the 1 ms per turn overhead goal. Kept as is for 0.2.0 (every call recorded at once). Options later: batch the rows at the end of the turn (loses a crashed turn's figures) or `synchronous=NORMAL` (affects the whole database).

## 2026-12-16 — Checkpoint purge
- **Done:** checkpoints are purged on the first write of each new turn: at most 50 turns per workspace (`MAX_TURNS`), and turns older than 30 days (`MAX_AGE_NANOS`, age read from the turn id). The newest turn is always kept, so `undo` still works. A purge error is ignored and never fails a write. Constants in `checkpoint.rs`, no config option.
- **Verified:** `cargo test --offline -p veloce-policy` (5 tests, 4 new: cap of 50 keeps the newest, a turn older than 30 days is removed, `undo` after a purge, the newest old turn is kept); clippy `-D warnings` and `cargo fmt --check` clean.
- **Not verified:** the write-does-not-fail path when the purge errors; concurrent write and undo; disk usage on a real history.
- **Limits:** the purge runs only when a new turn starts, so a workspace with old turns keeps them until its next turn. Turn directories whose names are not numbers are never purged.

## 2026-12-16 — Prices and `veloce usage` (cost tracking, step B)
- **Done:** each model call gets its cost when recorded: `[prices."provider/model"]` from the global `config.toml` first, else the `cost` object of OpenCode's `/models` (hourly and daily factors, UTC). Published prices are kept in `prices/<provider>.json`, written by any model listing and refreshed in the background at the start of a turn (OpenCode only, after 24 h; ignored after 7 days): no network at startup and no turn waits. New command `veloce usage` (`--since`, `--bot`, `--room`, `--conv`, `--by`, `--json`), partial totals marked.
- **Unknown cost (NULL):** no price, a condition or key that is not understood, two factors matching at once, cache tokens without a cache price, a call reporting no tokens, `claude-code`.
- **Verified:** 124 tests, clippy and fmt clean; price parsing, config override, cache deduction, background fetch and `provider models` against a fake local server, `veloce usage` on a test database.
- **Not verified:** no real call to OpenCode; that a factor applies to cache reads as to the rest.
- **Limits:** OpenRouter's published prices are not read (the billed price depends on the route taken): use `[prices]`. Calls made before the first successful fetch keep no cost. `clean` leaves `prices/`. A `config.toml` with `[prices]` is refused by 0.1.0.

## 2026-12-16 — Turn cost in chat and `serve` (cost tracking, step C)
- **Done:** the line ending a turn in a chat or a room shows its cost when known, consulted bots included (`≥ … (partial)` if some calls have none). `serve`: optional `cost_usd` and `cost_partial` in `message_end`, new method `usage.summary` with the filters and output of `veloce usage --json`.
- **Fixes to step B:** `clean` erases `prices/`; leaving the program or `serve` waits at most 100 ms for background work (runtime `shutdown_timeout`); parsed price files are kept in memory until their date or size changes (130 models, release build: 0.92 ms per call before, 8 µs after).
- **Verified:** 127 tests, clippy and fmt clean; chat line and `message_end` with the binary against a fake local server; `usage.summary` against `veloce usage --json` over `serve --stdio`. The exit delay is tested with a sleeping blocking task, not a real slow DNS.
- **Limits:** a cancelled or failed turn shows no cost (its calls are still in `veloce usage`). `usage.summary` reads the whole table.

## 2026-12-16 — Warning about the missing bubblewrap sandbox
- **Done:** `doctor` names what leaks without bubblewrap (landlock only, or no sandbox): an approved shell command can read `~/.veloce/env` (API keys), with the install line `apt install bubblewrap`. The path is the real `env` of the global directory (`VELOCE_HOME` included). `docs/LLM.md` says the same in "Where things live".
- **Verified:** 14 + 7 + 2 tests in `veloce` and `veloce-i18n` pass; clippy `-D warnings` and `cargo fmt --check` clean.
- **Not verified:** the rendered `doctor` text on a machine without bubblewrap (no such machine checked here; bwrap is installed on this one).
- **Limits:** the wording is a warning only: no change to the policy. Under landlock or no sandbox, a shell command still asks for approval, except under `yolo`, which allows it. Nothing forces `Ask` yet. `doctor` cannot tell "bubblewrap installed but unable to run" (user namespaces disabled) from "absent": the detection in `sandbox::detect` does not distinguish them.

## 2026-12-16 — Session identifier per conversation
- **Done:** `Request` has an optional `session`. The OpenAI-compatible, Anthropic and Responses clients send it in the configured session header, and keep the process identifier when it is absent. Core sets it to an FNV-1a hash of the conversation key (`chat#<id>`, `chat#<id>/<bot>` for an `ask` whose conversation exists, `room:…`): stable across restarts, distinct per conversation. Compaction uses its conversation's key; the judge sends none.
- **Verified:** `cargo test --offline` passes, 129 tests (127 before, 2 new: each of the three Zen routes sends one session per conversation and falls back without one; the hash is stable and distinct per conversation). Clippy `-D warnings` and `cargo fmt --check` clean.
- **Not verified:** a real OpenCode server (only the fake one); that OpenCode's cache actually improves.
- **Limits:** the hash does not include the data directory (the store exposes no path to `core`), so two installs with the same key and conversation number would share a session. A bot called by `ask` without a conversation of its own sends no session (fallback).

## 2026-12-16 — Changed prices and price retries
- **Done:** an open session or room takes a changed `[prices]` at the next turn (`Session::refresh` and `Room::refresh` also copy the pricing of the freshly built bot; no extra config read). The one-hour delay between two price fetches is now common to the process, by price file and address, so bots rebuilt for each `ask` no longer retry after a failure.
- **Verified:** `cargo test --offline`, clippy `-D warnings` and `cargo fmt --check` clean; 3 new tests, each failing without its fix.
- **Limits:** the delay is per process: a new `veloce` process tries again at once.

## 2026-12-16 — Simultaneous sessions of a bot
- **Finding:** the M3 limit (two sessions of a bot in a folder mixing their conversation) no longer reproduces: `Archive::open` takes a non-blocking file lock per archive key. A second `chat`, or `serve`, on an open conversation is refused; `chat --new` gets its own. No change to the code.
- **Done:** M3 limit marked as fixed; one test with two sessions open at once.
- **Verified:** with the binary and the mock provider: two `chat`, `chat` then `serve --stdio`, `chat --new`, six first starts at once (one passes, five are refused). The new test fails with the lock neutralised. `cargo test --offline`, clippy `-D warnings` and `cargo fmt --check` clean.
- **Limits:** the second session is refused rather than given a conversation of its own, and the message does not mention `--new`; `serve` keeps a conversation locked once opened.

## 2026-12-16 — Message for a conversation open elsewhere, two windows in one process
- **Done:** a conversation already open elsewhere raises its own error, `ConfigError::ConversationBusy`, instead of the store's raw text. `chat` tells the user to use `--new` or `--conv <id>`, and says that a running `veloce serve` keeps its conversations open. A room in use raises `RoomBusy`, which asks to close it there. Behaviour unchanged: still refused. Detection compares the store's `ALREADY_OPEN` constant (`config::attach_error`), because the store returns plain strings everywhere.
- **Verified:** `cargo test --offline` passes, 134 tests (133 before, 1 new): `tests/windows.rs` opens one conversation twice in the hub and sends from one window; neither is refused, both receive the user message and the reply's events, and the database holds one user and one assistant message. The refusal test in `memory.rs` now checks the variant. Clippy `-D warnings` and `cargo fmt --check` clean.
- **Not verified:** the rendered message in the real CLI (no second `chat` run against a live lock here); the room message with a real `veloce room`.
- **Limits:** the hub's retry loop still compares the constant as a string (same value, not a typed error). The room message only says to close the other process.

## 2026-12-16 — bubblewrap and landlock removed, Hermes-style security
- **Done:** no more isolation at the system level. The user chose the model of Hermes Agent: the operating system is the only real barrier (container or VM, at the user's choice), what runs in the process only prevents accidents, and API keys are removed from the environment of shell commands. `sandbox.rs` is now `exec.rs`; `Mode` and the `sandbox` line of `doctor` are gone, as are the `landlock` dependency and `walkdir` in `veloce-policy`. No Docker files (the user does not want them for now).
- **Automatic commands tightened**, since they now read the real disk: `rg` is no longer in the list; quotes, wildcards, recursive `grep`, `grep -f`, `--output`, `--ext-diff`, `--textconv`, `--files0-from` (abbreviations too) and values glued to an option ask; every other argument is resolved (links followed) and must stay in the workspace, outside the Veloce directory and not be a secret file.
- **Behaviour changes:** a command allowed by a `policy.toml` rule now has network access and sees the whole disk; `rg` asks.
- **Verified:** `cargo test --offline`, 133 passed; clippy `-D warnings` and `cargo fmt --check` clean; `doctor` prints no `sandbox` line. Release binary: 12,111,720 bytes before, 12,094,440 after.
- **Not verified:** no session with a real model.
- **Limits:** the checks are heuristics, not a barrier. `git log -p` and `git diff` run without asking and show what git holds, committed or modified secret files included; they also run the programs named by the git configuration (`diff.external`, `core.fsmonitor`).

## 2026-12-16 — Version 0.2.0 prepared
- **Done:** version bumped to 0.2.0. Since v0.1.0: OpenCode providers (`opencode`, `opencode-go`), cost tracking and `veloce usage`, purge of old checkpoints, one conversation per open window with a clear message, bubblewrap and landlock removed (see above).
- **Verified:** `cargo test --offline`, 133 passed; clippy, `cargo fmt --check` and `scripts/test-install.sh` clean; static x86_64 binary built, 12,239,152 bytes, prints `veloce 0.2.0`.
- **Not done:** signature (the minisign key asks for its password), tag, push, GitHub release. x86_64 only (no `cross`).

## 2026-12-16 — Web interface (desktop and phone) and reasoning levels
- **Done:**
  - `veloce serve` serves the interface (Svelte, `apps/ui`, embedded in the binary) and the WebSocket on one port, with Host/Origin checks and a strict CSP. Contract: `docs/PROTOCOL.md`.
  - Screens: conversations, chat with tool traces, permission requests, bots, providers, first-run assistant, usage, settings; installable on a home screen; English and French.
  - Pairing: each browser is a revocable device (hashed secrets, `HttpOnly` cookie, single-use link, QR code or 8-character code). `veloce open`, `veloce pair`, `veloce web nginx --domain`, `[web] public_url`, web checks in `doctor`.
  - Reasoning level (`off` to `max`) per bot, conversation or message, mapped for Anthropic, claude-code, OpenAI-compatible, Responses and Gemini.
  - Release and install: `release.sh` builds the interface with bun first and stops if bun is missing or the build fails; `install.sh --service` without `--provider`/`--model` creates no example bot (`init --no-bots`), so the first-run assistant appears, enables lingering on a machine without a screen, and prints the two commands to connect a phone.
  - Docs: `README.md`, `docs/VPS.md` (French and English), web section of `docs/LLM.md`.
- **Verified:** `cargo test --workspace` (214 passed), `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, UI `bun run test` (67 passed) and `bun run check` (0 errors), `scripts/test-install.sh` (fake cargo, bun, systemctl, loginctl). `release.sh --no-upload` with a throwaway key: static x86_64 binary of 13,160,880 bytes with the interface embedded (12,239,152 before; budget 15 MB); `veloce --version` in 3.2 ms median, 5.4 ms p95 (200 runs). With the binary, a temporary `VELOCE_HOME` and port 7991: `init --no-bots`, `web nginx`, `pair`, `POST /api/pair`, `open`.
- **Not verified:** no real model call, with or without a reasoning level (fake servers only: the parameter names and accepted values may differ on the real APIs); no real phone (QR scan, "Add to home screen", whether the installed icon keeps the pairing on iOS); no real nginx, certbot or DuckDNS; the installer on a fresh VPS (real `systemctl`, `loginctl enable-linger`); no aarch64 build.
- **Limits:** devices are revoked from the interface only (no command). The service always listens on port 7878. `install.sh --version` of a release without `--no-bots` falls back to the example bots. The install line in the docs needs a published release with the interface.
- **To do before release:** version bump (still 0.2.0), signature with the real key, tag and GitHub release.

## 2026-12-16 — Web interface: end-to-end tests and security review
- **Done:** 19 Playwright tests against the real `veloce serve` (`cd apps/ui && bun run e2e`, after `bunx playwright install chromium-headless-shell`), under the real CSP and Trusted Types. Six bugs found and fixed (`~/…` in the folder picker, phone layout, reasoning block, tables, titles, a provider label).
- **Security fixes:** tool call ids are never given twice in a conversation (a late "allow" could apply to a later command); look-alike spaces are shown in the permission dialog; reflection shows what it asks to write; revocation is checked before every request; a revoked device cannot create a pairing; cookie values capped; rate limit in the nginx block (regenerate an already pasted block); `turn.undo` only reverts this conversation's turn.
- **Accepted risks:** a paired device is as powerful as a shell on the server; a stranger can keep the *typed* code locked (link and QR still work); on a shared desktop the 60 s link of `veloce open` shows in the process list; on 127.0.0.1 cookies are not separated by port.
- **Verified (merged code):** `cargo test` 219 passed; clippy `-D warnings` and `cargo fmt --check` clean; 67 UI tests; 19 end-to-end tests; `scripts/test-install.sh`.
- **Not verified:** real nginx, certbot and DuckDNS; a real phone, Safari or Firefox; reasoning levels against a real model; `nginx -t` on the generated block.
- **Added at the end:** `veloce web caddy`, the simplest reverse proxy (and the one on the development machine). Caddy has no built-in rate limit, unlike the nginx block.
- **Left:** a permission request still waiting is lost when the server restarts (history is saved at the end of a turn); no Web Push notifications yet.

## 2026-12-16 — Version 0.3.0 prepared
- **Done:** version bumped to 0.3.0; static x86_64 release candidate with the web interface (13,193,648 bytes).
- **Verified:** upgrade from the released 0.2.0 binary (conversations and bots read, a turn run, 0.2.0 still reads the data); the candidate serves the interface and refuses an unpaired browser.
- **Not done:** trial by the user, merge into `master`, push, signature, GitHub release. x86_64 only.

## 2026-12-16 — Version 0.3.0 tried and merged
- **Verified (user's trial):** the release candidate works.
- **Done:** `web-ui` merged into `master` and pushed.

## 2026-12-16 — Provider and model per conversation
- **Done:** `conversation.set_model`, `provider`/`model` on `conversation.create` and `Conversation` (two nullable columns, added to existing databases, kept by export/import); a model selector in the chat and on the new conversation screen, which also shows the bot's thinking level when the conversation has none; a conversation whose provider became unusable offers to go back to the bot's model.
- **Verified:** `cargo test --offline`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, UI `bun run check` and `bun run test`.
- **Not verified:** no real model call; the interface was not tried in a browser (no Playwright browser here, `bun run e2e` not run).
- **Limits:** `/model` in `veloce chat` changes the bot, not a conversation that chose its own model. Switching between two Anthropic-compatible providers sends the earlier signed thinking blocks to the new one, which may refuse them. `claude-code` is offered even when the program is not installed.

## 2026-12-16 — Several messages in a row
- **Done:** a message sent during a turn is read between two tool steps (`Text` parts beside the tool results, event `absorbed`); what the turn did not read makes a single next turn, after a cancellation too. Rooms and consulted bots unchanged. The interface no longer blocks sending while the bot works. OpenAI-compatible and Responses adapters send that text as a user message after the results; the `smart` judge sees it as part of the request.
- **Verified:** `cargo test --offline` (229 passed), `cargo clippy --offline --all-targets -- -D warnings`, `cargo fmt --check`, UI `bun run check` and `bun run test` (80 passed), `bun run e2e` (20 passed).
- **Not verified:** no real model call: whether each API accepts user text after tool results (Anthropic with thinking, OpenAI-compatible servers with strict role order, reasoning models expecting their earlier reasoning); no real phone.
- **Limits:** `claude-code` cannot resume its waiting program with an added message: it restarts one with the history as text. A message sent during the last step of a turn (no tool left) waits for the next turn. `veloce chat` still reads one message per turn.

## 2026-12-16 — Attachments, server side
- **Done:** `POST`/`GET /api/attachments` (streamed to a temporary file, then renamed), `attachments` on `message.send`, `image` content part (reference only), images converted by each provider at request time (3 latest user turns), other files copied per conversation and readable without asking, "missing" text when the cache is gone. Injected and merged messages keep their files.
- **Verified:** `cargo test --offline` (242 passed), `cargo clippy --offline --all-targets -- -D warnings`, `cargo fmt --check`, UI `bun run check` and `bun run test` (80 passed); release binary 13.2 MB.
- **Not verified:** no real model call with an image; no upload through a real reverse proxy or a phone; no 100 MiB transfer; `bun run e2e` not run (disk full).
- **Limits:** no interface yet: `user_message` sent to other windows carries the text only, and history shows no image. `read` takes UTF-8 up to 2 MB, a larger or binary file needs `shell`, which asks. A file with a secret-looking name (`.env`, `*.key`) stays refused. Consulted bots do not get the files. `GET` loads the file in memory. No quota and no cleanup of the cache. PDF and `veloce chat` left out.

## 2026-12-16 — Attachments, fixes before the interface
- **Done:** tests keep the cache in their own folder; `GET /api/attachments/<id>` is sent in 64 KiB pieces; deleting a conversation (or a bot with its data) removes its `conv-<id>`, `clean` empties the cache (our names only, no link followed; no age threshold: nothing is referenced after `clean`); an empty cache root no longer makes `forget` act in the current folder; `user_message` carries `attachments`.
- **Verified:** `cargo test --offline` (246 passed, with a decoy `XDG_CACHE_HOME` left intact), `cargo clippy --offline --all-targets -- -D warnings`, `cargo fmt --check`, UI `bun run check`, `bun run test` (80 passed) and `bun run e2e` (20 passed), release build.
- **Not verified:** no real model call; no 100 MiB transfer; no reverse proxy or phone.
- **Limits:** uploads stay until `clean` (shared by digest between conversations), no quota. `export` leaves them out: after `clean` and a restore, history says they are missing.

## 2026-12-16 — Attachments, interface
- **Done:** paste, drop on the conversation and "Attach files" button; upload at once with progress and errors (over 100 MiB refused before sending), preview chips with removal; files without text can be sent, also during a turn. Images are reduced in the browser (longest side 1568 px; a light PNG stays PNG, else WebP or JPEG 0.85; GIF untouched; the original if reducing fails or weighs more). The conversation shows thumbnails (click to enlarge, Escape closes), name and size chips and "Missing file", from the event and from the history, without the `Attached file:` line. No new dependency, no server change (images load from `GET /api/attachments/<id>` with the cookie; the CSP forbids `blob:` previews, so a thumbnail appears once uploaded).
- **Verified:** `bun run check`, `bun run test` (89 passed), `bun run e2e` (24 passed, Chromium, phone viewport emulated): paste, drop, file chooser, removal, too large, image alone, other window, reload, deleted cache, sending during a turn; release build.
- **Not verified:** no real phone, Safari or Firefox (soft keyboard, camera and gallery, system clipboard, HEIC, WebP fallback); paste and drop are events made in the page, not the system's; the look was not reviewed by eye; no network or 401 failure during an upload; no real model call.
- **Limits:** after a reload, a file other than an image bears the name of the bot's copy (spaces as `_`) and cannot be downloaded from the thread. Messages sent during a turn with files only join the preceding one after a reload. A reduced image loses its EXIF data, one sent as is keeps it (location included); an animated WebP or PNG that is reduced becomes still.

## 2026-12-17 — Attachments, three fixes
- **Done:** the interface always writes JPEG, PNG and WebP again (told by their content), upright, even if heavier; if it cannot, the file is not sent and its chip says so. Deleting a conversation (this window, another, a bot with its data) drops its unsent text and files and stops their uploads (`conversations_deleted`). A `file` part keeps the original name of a file beside the line the model reads: name and download after a reload. Fixed on the way: a window showing a conversation reopened it while another deleted it, and the deletion failed.
- **Verified:** `cargo test`, clippy, fmt, `bun run check`, `bun run test`, `bun run e2e` (Chromium: GPS metadata gone from the stored JPEG, PNG and WebP, JPEG and PNG upright, download name, deletion from elsewhere), release build.
- **Not verified:** no real phone, Safari, Firefox or real camera file; no real model call.
- **Limits:** HEIC and other formats the interface does not know are sent with their metadata, as are GIF. An animated PNG or WebP becomes still. A WebP with an EXIF orientation is not turned by Chromium. Messages with files only, sent during a turn, still join the preceding one after a reload (nothing marks where a message starts without changing what the model reads). A deletion by the CLI is only noticed when the list is read again, and not if the number was given again meanwhile. `set_folder` and `set_model` on a conversation shown in another window may fail for the same reason as the deletion did. An older version cannot read a conversation holding a `file` part.

## 2026-12-17 — HEIC photos refused in the interface
- **Decision:** HEIC/HEIF refused for now, in every browser, and always: they keep their GPS position and the model does not read them as images.
- **Done:** the interface tells them by the `ftyp` box (major brand, AVIF with `mif1` left out when `avif`/`avis` is among its compatible brands), whatever their name and announced type; the chip shows `upload_heic` and nothing is sent. This refusal is in the interface only, not on the upload route: the server still accepts a HEIC sent to `POST /api/attachments`.
- **Verified:** `bun run check`, `bun run test`.

## 2026-12-17 — Tools of a step in parallel
- **Done:** `ask` calls run at once with each other and with other tools, reads at once with each other; anything else keeps the order; two asks of the same bot follow each other. Results are kept by `call_id`, in the order of the calls; stopping keeps those already known. One permission request at a time per conversation, nested bots included (shared lock around the answers). `delegated` carries `call_id`, used by the interface; the hub gives an arriving window the right call; `veloce chat` names the bot when two write in turn. The description of `ask` says that several run at once. Fixed on the way: tokens of the judge or of bots left from a stopped turn were added to the next one.
- **Verified:** `cargo test --offline` (263 passed; the 13 new concurrency tests 30 times in a row), clippy, fmt, `bun run check`, `bun run test` (102 passed), `bun run e2e` (31 passed, two consulted bots on screen), release build.
- **Not verified:** no real model call; no real `claude` program (its calls one at a time or backwards are tried with the fake one); `veloce chat` with two bots at once not run by hand; no real phone, Safari or Firefox.
- **Limits:** two bots editing the same files can overwrite each other (same folder, no lock across a bot's steps). A write does not wait for a bot asked before it. A call waiting for its turn (second ask of a bot, permission held by another) shows as in progress. The text of bots writing at once interleaves in `veloce chat`. With `claude-code`, whether calls overlap at all depends on the program: one that sends the next `tools/call` only after an answer still works, since Veloce has run them all from the message.

## 2026-12-17 — Background asks, core (step A)
- **Done:** `ask` takes `wait` (default true). With `false`, the policy is applied as before, then a ticket comes back at once; the answer is added between two steps, and the turn waits for it (or for a message of the user) before ending. The bots at work belong to the turn (polled with it, never spawned): stop, error, `pass` and the step limit drop them at once, their memory free for the next turn; answers already there are kept, and the stopped ones are answered as such. Calls to one bot follow each other in the order they were made, across steps. New history part `answer`, read by each provider as an element naming the bot and the ticket, not taken for the user's words (judge, summaries, turn count). Events `ask_sent` and `ask_answered`; the hub gives them to a window arriving; `veloce chat` shows them. What a stopped bot had spent counts in the turn.
- **Verified:** `cargo test --workspace --offline`, clippy, fmt, the new and concurrency tests 20 times in a row, `bun run check`, shape of the request for each API, `claude` resumed or restarted with the fake program, `bun run test` (102 passed), `bun run e2e` (31 passed, interface unchanged), release build (13.3 MB).
- **Not verified:** no real model call, no real `claude`; `veloce chat` not run by hand; web interface not adapted (step B).
- **Limits:** with `claude-code`, an answer after a reply without any call, or beside a message of the user, starts a new program with the history as text. A stopped ask is answered `stopped before answering`, except in a consulted bot dropped with the turn that asked it, whose history is not saved. No bound on the background asks of a turn other than 50 steps, nor on how long the turn waits for them. A window arriving does not get what the bots had already done.

## 2026-12-17 — Background asks, web interface (step B)
- **Done:** a background `ask` keeps its ticket number and shows "in background" past the result of its ticket, then the answer (or the failure, or "not finished" for a stopped bot) in its place. An answer never shows as a message and does not cut a turn, live or read from the history. When a message cuts a turn, what concerns a call above it (bot's work, permission, answer) goes to that call; the end of the turn ends every part. A call given again to a view that reopens is not added twice. While answers are expected, the running reply names the bots; the field and Stop stay usable.
- **Verified:** `cargo test --workspace --offline` (293 passed), clippy, fmt, `bun run check`, `bun run test` (110 passed: live, cut turn, reused ids, replay, history), `bun run e2e` (32 passed; the new one has two background bots, a message and a reload meanwhile, a permission of one of them, then the history, with no horizontal scroll at 390 px), release build (13.3 MB).
- **Not verified:** screenshots taken (`background.spec.ts`), not looked at; no real model; no real phone.
- **Limits:** no event says that a bot only waits, so the line naming the awaited bots shows as soon as an ask is unanswered. After a page reload during a turn, the texts and messages of that turn are missing until its end (as before).

## 2026-12-17 — An answer given while a window was away is replayed
- **Done:** the hub keeps an answered background ask in the events given to a window arriving during the turn (`tool_call_requested`, `ask_sent`, `tool_result`, `ask_answered`, in that order even if the answer came before the ticket), instead of dropping it at `ask_answered`; it is still dropped at the end of the turn and when its bot ends. A window opening after the answer but before the end of the turn therefore shows the answer, not "awaited". The interface needed no change.
- **Verified:** `cargo test -p veloce-core -p veloce --offline`, clippy, fmt, `bun run check`, `bun run test`.

## 2026-12-17 — Version 0.4.0 prepared
- **Done:** version bumped to 0.4.0 (0.3.1 was never released: the notes start from 0.3.0); static x86_64 binary built with the web interface (13,476,272 bytes), prints `veloce 0.4.0`.
- **Verified:** `cargo test --workspace --offline` (293 passed), clippy, fmt, `bun run check`, `bun run test`. Background asks tried by the user with real models: two bots at once, messages meanwhile, Stop.
- **Not verified:** `bun run e2e` and `scripts/test-install.sh` not run again after the bump; upgrade from the released 0.3.0 binary; pasting a real screenshot, a file other than an image, a message during the turn of a bot that does not use Claude.
- **Not done:** push, signature, tag, GitHub release. x86_64 only.

## 2026-12-17 — Catching up with a running turn
- **Done:** a window opened or reloaded during a turn shows all of it (messages with their files, text, reasoning, calls and results, consulted bots, background asks, the waiting permission), then goes on live. The hub keeps a journal of the events of the turns not ended (`journal.rs`), in place of the list of running calls and background asks: consecutive text of a bot is joined, about 1 MiB is kept, the oldest detail going first. It is read and followed under one lock. A turn is stored before the hub learns it ended, so the history given stops before the turns still in the journal. The server stops the old relay before answering and starts the new one after the replay; the interface drops what came before the answer instead of keeping it from the previous view.
- **Verified:** see the tests `replay.rs` (opening mid-turn, and 60 turns opened while they end), `journal.rs`, the interface stores.
- **Not verified:** no real model, phone, Safari or Firefox; a replay near 1 MiB on a slow link.
- **Limits:** a replay longer to send than 1024 live events take to come makes the interface open again. Rooms are not served by the hub, so not concerned.

## 2026-12-17 — Update from the web interface
- **Done:** the server looks for a new version (after 10 s, then every 6 h) and tells the interfaces; a button (sidebar, or top of the home screen on a phone) opens a window to install it now, or once all bots are done, with cancel and retry. It installs only as the installed service (the process is the unit's `MainPID`), else it shows `veloce update`. New turns are refused only while the binary is replaced (`Hub::close`, under the lock that starts turns). A helper (`apply.rs`: a copy of the old binary, run by `systemd-run --user`) renames the new one into place, restarts, asks `/health` for the version, and brings the old one back if needed. The page loads again once when the server changed version; drafts and uploaded files are kept across it (and across a manual reload).
- **Database:** no schema version. Changes so far only add tables and columns, and every write names its columns: an older binary reopens the database of a newer one. It cannot read message parts it does not know (`answer`, `file`, from before 0.4.0). A future destructive migration would break the way back.
- **Verified:** tests `gate.rs`, `apply_tests.rs`, `updates_tests.rs`, interface stores, `e2e/update.spec.ts` (the `update.*` replies faked).
- **Not verified:** no real `systemd-run`, `systemctl`, restart or release source; screenshots not looked at; no real phone.
- **Limits:** programs a bot left running in the background are in the group of the service and end with the restart. A `veloce chat` or `veloce room` in a terminal is another process: not waited for, not cut. If the helper dies, or the machine stops, between the rename and its check, the new binary stays without the way back (the old one is in `veloce.old`). An upload under way is cut.

## 2026-12-17 — Update: path of a replaced binary
- **Fixed:** once its file is replaced, Linux gives the running binary the path `veloce (deleted)`. The server used it to restore the old binary after a dead helper (nothing was put back, without a word) and to tell whether the service runs it (`manual` after a rollback or a `veloce update` without restart). One function, `veloce_providers::this_program`, now gives the real path; restoring without the old binary is an error.
- **Verified:** tests of the stripping and of the restore without an old binary, `apply_tests.rs`, `updates_tests.rs`.
- **Not verified:** no real replacement of a running binary by the server.

## 2026-12-17 — Shell commands in the background, chosen duration
- **Done:** `shell(command, timeout?, wait?)` and `job(ticket, stop?)`. `later.rs` now runs asks and commands with one numbering; a late result is the same `answer` part and `ask_sent`/`ask_answered` events with `command`, so 0.4.0 still reads the conversation and the replay journal keeps running calls. The model reads it as `<job_result>`, told that the user did not write it. A command gives its output at its timeout or stop; the start and end of a long one are kept (32 kB each per stream). `[shell] max_timeout` in the global config. A `claude-code` run now waits 45 min for its results (30 min before): a permission of 10 min and a command of 30 min.
- **Verified:** tests of `shell.rs`, `journal.rs`, `shell_background.rs`, interface stores.
- **Not verified:** no real model or `claude`; no command actually waited for 30 minutes; no e2e, screenshot or phone.
- **Limits:** a process that leaves the group (`setsid`) is not killed. Several long commands waited for in one message may exceed what a `claude-code` run waits: a new one is then given the history. A server killed outright leaves the commands running, as before. No bound on how many commands run at once.

## 2026-12-17 — Processes that outlive the turn
- **Done:** `shell(command, keep: true)`, `job(process)`, `process.*` methods and `processes` notification, "Running processes" window (desktop and phone), warning in the update window. The registry (`veloce-tools/src/processes.rs`) belongs to the hub, so `veloce chat` and `room` refuse `keep`; one server per Veloce directory holds it (file lock). Permission of its own (`Access::Keep`, rules of `keep`). 5 running per project, checked and launched under one lock. A group is signalled only while its leader is not reaped; a command that ends takes the rest of its group with it. No process id is written: after a restart, entries are `stopped`. `veloce serve` now ends on SIGTERM and SIGINT by stopping them (SIGTERM, 2 s, SIGKILL), within a few seconds, so that a restart does not wait for systemd.
- **Verified:** tests of `processes.rs`, the policy, `tests/processes.rs`, `e2e/processes.spec.ts`.
- **Not verified:** no real model, judge or `claude`; no real systemd restart or update; no real phone, screenshots not looked at.
- **Limits:** a process that leaves its group (`setsid`) is not stopped; a server killed outright, or ended by a closed terminal (SIGHUP), leaves them running and shows them `stopped`. `veloce bot rm` or `conv rm` from the command line does not reach the processes of a running server. 20 ended entries are kept.

## 2026-12-17 — Spending limits
- **Done:** optional limits in dollars per turn and per day, in Settings (`spending.get`, `spending.set`, `spending.json`). Checked before every model call: reply, summary, judge, reflection, bots consulted. A turn counts all of its branches together; a day is the server's local day, all conversations and processes on the same database. Past a limit, no summary, no reflection, and the judge is not asked: the question goes to the human.
- **Choices:** `claude-code` has no price and is never stopped. On other providers a call without a known price is not counted, but is refused once a limit is reached. An unreadable file refuses billed calls. A turn is one bot's reply, in a room too.
- **Verified:** tests of `limits.rs`, `tests/limits.rs`, the day total, `spending.set`, the form, `e2e/settings.spec.ts`.
- **Not verified:** no real model, price list or `claude`; no real phone, screenshots not looked at; no real change of day or daylight saving time.
- **Limits:** a limit can be passed by one call per branch at work. Replies cut by Stop or an error are not counted. A turn refused at its first call keeps nothing of the message. An older version ignores `spending.json`, and refuses a backup that contains it.

## 2026-12-17 — Subagents
- **Done:** `subagent(task, wait?)`, turned on per bot by `subagent` in `tools`: copies of the calling bot through `Consultation` and the tickets of `later.rs` (`agent/subagent.rs`). A copy takes what the bot has at that moment (conversation model and effort, policy and ceiling, folder, rules, system prompt without what a room adds), a provider of its own, no history, no archive, no reflection. 4 at once per turn, consulted bots included; same `undo` point, spending count and permission queue as the turn. Interfaces show "Subagent n".
- **Choices:** its tools are those of the bot among `read`, `glob`, `grep`, `write`, `edit`, `shell`, `http_fetch`, `job`, `memory_search`, `doc_read`, `skill_load`; `keep` is refused. The judge of its calls is given what the user asked, not the task written by the model. No bound on how many a turn may start in all.
- **Going back:** an older version does not know the tool: a bot with `subagent` in `tools` cannot be used until it is removed from its file (other bots are not concerned). Its conversations stay readable.
- **Verified:** `tests/subagent.rs`, one test in `tests/rooms.rs`, interface unit tests.
- **Not verified:** no real model or `claude`; no real phone or browser, no e2e; `veloce chat`.
- **Limits:** a copy has no pruning or summary: a long task can exceed the context window. A bot allowed to run `shell` can start programs, `veloce` included, that these bounds do not reach. After a reload, a waited copy shows its task and report, not its steps, as for `ask`.

## 2026-12-17 — Notifications
- **Done:** Web Push, off by default, turned on per paired device in Settings, for a permission asked and a turn ended or failed (`serve/push.rs`). Encryption (RFC 8291) and VAPID with `aws-lc-rs`, already linked by TLS: no crate added to `Cargo.lock`. The hub publishes what may be told in a bounded channel that no turn waits on (`Hub::notices`). Key and subscriptions in `push.json`.
- **Choices:** the notification carries the name of the bot and a fixed sentence, not the title of the conversation (it is taken from the first message). Silence is asked for at each event (`presence_asked` / `push.seen`, 2 s) rather than remembered, so that a hidden tab or a locked phone never counts. The notifications have a worker of their own (`push-sw.js`, scope `/push/`): `sw.js` and its cache of the application are unchanged. A window of any device showing the conversation silences all.
- **Verified:** vector of RFC 8291, VAPID signature, events and silences, expired subscription, revoked device, refused addresses (fake transport); `tests/notices.rs`; interface unit tests; once in headless Chromium with a simulated push service: both workers registered, turned on and off.
- **Not verified:** no real push service, browser push, phone or iPhone; no notification seen on a screen.
- **Limits:** where a proxy is the only way out, nothing is sent. A notification that cannot be delivered is not tried again. A browser that replaces its subscription by itself turns them off until they are turned on again.

## 2026-12-17 — Tool steps per turn
- **Done:** the fixed limit of 50 tool steps is now a setting, 200 by default, 1 to 1000, in the spending card of Settings (`max_steps` of `spending.get` and `spending.set`, kept in `spending.json`). Read when the turn starts and shared with the bots it calls on, each with its own count. The stop message is translated (English for a delegated turn) and says how to go on; the work is kept.
- **Choices:** no setting per bot. Not in `config.toml`, which 0.4.0 refuses with unknown fields. A file without the field, or unreadable, gives 200; a value out of bounds makes the file unreadable, so billed calls are refused as for any other fault in it.
- **Verified:** tests of `limits.rs`, `tests/limits.rs`, `tests/subagent.rs`, `spending.set`, the form, `e2e/settings.spec.ts`.
- **Not verified:** no real model or `claude`; no `veloce chat`, room or phone; screenshots not looked at.

## 2026-12-17 — Memories and skills that failed
- **Done:** `memory_save` and `skill_write` only offer the scopes that exist in the conversation: without a folder, `me` and `global`, and `global` for a skill. `skill_write` says which names it accepts, the `veloce-` prefix being reserved. A skill asked for the `project` scope without a project is refused, before any permission is asked, instead of being written as global.
- **Choices:** a skill that names no scope is still global without a project. The reflection prompt is unchanged.
- **Verified:** tests of `tests/skills.rs` (schemas, consulted bot, refusals, reflection without a folder), `tests/memory.rs`, clippy.
- **Not verified:** no real model or `claude`; no room.
- **Still lost:** a reflection makes one model call, keeps at most 3 calls and gives no result back to the model, so a refused one is not retried. It only runs after a turn that ends well. Its permission requests hold the end of the turn, and Stop drops what it was writing.

## 2026-12-17 — Long turns
- **Done:** during a turn, from the second step, beyond 70% of the window the oldest tool results and bot answers over 2,000 characters are replaced, in the copy sent only, by a short note until below 40%. History, database, interface and `undo` keep everything. The request for a summary is bounded: each text to 4,000 characters, the whole to half of the window, whole messages left out in the middle.
- **Choices:** a mark in the turn says up to where results are left out, so that requests keep the same start until the window fills again. The last two steps, texts, calls and reasoning are never touched. Size is our estimate or what the provider counted, whichever is larger. Window: `context_window`, else 128,000 (64,000 for summaries, unchanged). Nothing for `claude-code` (`Provider::manages_context`).
- **Verified:** `tests/long_turn.rs`, `tests/core.rs`, `tests/usage.rs`, `tests/builtin.rs`, clippy.
- **Not verified:** no real model or `claude`, no real prompt cache; no consulted bot or subagent in a long turn.
- **Limits:** arguments of tool calls and the model's texts are not reduced, nor are the last two steps: a turn made of those can still exceed the window. `reflect` is unchanged.

## 2026-12-17 — A forgotten screen no longer silences the phone
- **Done:** a page only answers `presence_asked` if it was used less than 2 minutes ago, besides being visible on the conversation. Server and protocol unchanged.
- **Choices:** the `scroll` event does not count, as a conversation scrolls by itself while an answer arrives: scrolling is seen through `wheel`, `touchmove` and the pointer.
- **Verified:** `push.test.ts`, `bun run check`.
- **Not verified:** no real browser or phone.
- **Limits:** someone reading for over 2 minutes without touching anything also gets the notification.

## 2026-12-17 — `subagent` can be chosen when a bot is made or changed
- **Done:** the server and the command line accept `subagent` in `tools`; the editor failed with "unknown tool". It stays off for a new bot, in the editor as on the command line and at the first start.
- **Choices:** `setup::TOOLS` is every tool a bot can have; the default leaves `subagent` out. A test reads the lists of the interface and of `init.rs` so that they do not drift apart.
- **Verified:** tests of `setup` and `serve::bots`, `form.test.ts`, `bun run check`, clippy, `e2e/bots.spec.ts`, `bot new` and `bot set` on a throwaway home.
- **Not verified:** the interactive tool picker; no real model.

## 2026-12-17 — A permission window lost when a conversation is read again
- **Done:** a page that arrived, or reconnected, while a request was waiting could show only the banner. A conversation read again empties the view before the request is replayed, which closed the window, and a request already seen did not reopen it. Now only the requests the user put away stay closed.
- **Choices:** closing the window puts away all the requests then waiting; asking for it back undoes that. Kept in the page only: after a reload, a waiting request shows again. The window that reopens starts inert and unread, as any other.
- **Verified:** `e2e/permissions.spec.ts`, `e2e/reconnect.spec.ts` (new: connection cut while a request waits), `bun run check`.
- **Not verified:** no real phone or network.

## 2026-12-17 — Waiting for a command, and texts stuck together
- **Done:** a command waited for in the background showed as « Subagent 1 »; it now shows as « command #1 ». What a bot wrote after such a result was glued to what it had written before; it now starts its own block, as when read from the history, which was not affected.
- **Choices:** `awaited()` gives a command by its ticket, apart from the names of bots. `ask_answered` is only sent between two steps (a result that comes mid-sentence waits for its end, now tested), so the interface starts a new text after it. No protocol change.
- **Verified:** `bun run check`, `bun run test`, clippy and `--test background` of `veloce-core`.
- **Not verified:** no real browser, model or `claude`; no e2e.

## 2026-12-17 — Bot rights: on unless cut (core)
- **Done:** a bot file now says what is cut (`all`, then `-name`), so a new tool is on by itself and a cut one stays cut. `BotSpec.tools` stays the list of tools had, everywhere else. A new bot gets every tool, `subagent` included; `bot_create` without `tools` gives the parent's; `--tools all`.
- **Choices:** two functions in `config.rs` read and write every bot file. Old lists are read as they were, plus `subagent`; files are only rewritten when saved. `echo`, the bot of `veloce init` without network, keeps no tool. `can_create_bots` stays off.
- **Older Veloce:** it does not know `all`; such a bot, and its rooms, fail to open, the rest runs.
- **Also:** `bot show` prints the tools as in the file; `subagent` is documented in `veloce-team`.
- **Verified:** tests of `config`, `team`, every integration file of `veloce-core`, `veloce-proto`, `veloce-i18n`, of the binary `setup`, `serve::bots`, `init`, `claude_bridge` and `usage`; clippy, fmt, `bun run check`, `bun run test`; `init`, `bot new`, `bot set` and `bot show` in a throwaway home.
- **Not verified:** no older binary run (read in the 0.4.0 code), no e2e, no real model.
- **Next:** the "Bot rights" page.

## 2026-12-17 — Bot rights: the page
- **Done:** `/rights`, reached from the Bots page: one row per tool, one column per bot, an "All" column (asks first), and "can create other bots" apart. A click is saved at once, after reading the bot again; only that right changes. The interface has one list of tools (`bots/form.ts`).
- **Choices:** one queue for all changes, not one per bot: the server rewrites bot files in place and reads them all at each `bot.get`. "All" asks in both directions, and ignores project bots.
- **Limits:** a bot file that cannot be read makes every `bot.get` fail, so every column shows as unreadable. Saving a bot rewrites its file, without its comments, as the editor does.

## 2026-12-17 — Version 0.5.0
- **Done:** version 0.5.0 in `Cargo.toml` and `Cargo.lock`.
- **Next:** full test run, push, then `scripts/release.sh` by the holder of the signing key.

## 2026-12-17 — 0.6.0: interface rework, first pass (refused)
- **Done:** branch `ui-0.6.0`, steps 1 to 5 (`29cf8d2` → `0d604ad`): tokens, V logo, PBT keys, diode gauge, collapsible sidebar, floating dock, chat screen split into components, every page on the `lib/ui` primitives, 40 px tap areas.
- **Outcome:** refused by the user on 2026-12-18: new colours laid over the 0.5.0 interface, elements of the mockup missing. Taken up again below.

## 2026-12-18 — 0.6.0: chat screen per the mockup (steps 6, 6b)
- **Done:** `36d33a6`, `82ff00c`. Calls bar always on one line (38 px, 40 on touch), overlapping avatars, 1 px border; floating prompt without the green line, 1 px focus ring, PBT send key 42×34 that turns into Stop; split capsule `[model | effort]` with 5 pixel diodes, also in the Effort popup; inter-bot exchanges folded on one line, timeline when opened; Copy under every message and on code blocks and diffs; pixel 16×16 icons on every chat key.
- **Choices:** measured on the mockup rendered by Playwright, CSS ported almost as is; each point has a measured e2e assertion (`e2e/chat-mockup.spec.ts`). "Thinking" shows neither duration nor level (user's choice). Regenerate, Useful and others that need the server are only described in `specs/0.6.0-design/boutons-a-venir.md`.
- **Verified:** `bun run check`, 146 unit tests, build; e2e 46/46.
- **Not verified:** nobody has looked at the screenshots; no real phone.

## 2026-12-18 — 0.6.0: PBT keys, dark lines, mobile dock, logo, pages (step 7)
- **Done:** `5353694`. Every button is a PBT key (`ghost` removed); dark mode with faint lines and stepped surfaces; floating mobile dock with pixel icons, active pill and amber dot; the mockup's V logo on 5 screens, previews in Settings > Appearance.
- **Choices:** no `#1E222D` surface (not in the mockup); chips, menu rows and toasts stay flat as in the mockup. Eight pixel icons drawn by hand, to be checked by eye.
- **Verified:** `bun run check`, 146 unit tests, build; e2e 56/56 (`e2e/app-mockup.spec.ts`): no horizontal overflow at 1280×800, 390×780, 390×600, both themes; tap targets ≥ 40 px.
- **Not verified:** screenshots not looked at; no real phone, keyboard or notch.

## 2026-12-18 — 0.6.0: pixel companions (step 8)
- **Done:** `9b106c1` (server), `8ae0fcb`, `7ffe90c` (UI). Mochi removed (and its Settings choice); 12×12 pixel companions drawn in SVG, four silhouettes and six colours chosen from the bot name by default, calm animations per state (rest, work, wait, error), off under reduced motion and the "No animation" preference, poses still readable without motion. Optional `appearance` field in the bot file (12 rows of 12 characters + body, accent and eyes colours), strictly validated, absent = default, old files load unchanged. Appearance editor in the bot form: live preview of the four states, silhouettes, palette, eraser, mouse and touch painting, Reset. Bot frames tinted with the bot colour everywhere. One final set of 166 screenshots and the check page `specs/0.6.0-design/shots/index.html`.
- **Choices:** appearance stored on the server in the bot config (approved by the user); no setting to bring Mochi back; grid cells under 40 px visible but with a hit area of at least the touch target, checked in their own e2e.
- **Older Veloce:** `BotSpec` refuses unknown fields, so a bot with a drawn companion does not open in 0.5.0; bots without one are unchanged.
- **Verified:** `bun run check`, 151 unit tests, build; e2e 61/61 (`e2e/bots-look.spec.ts`); cargo test workspace and clippy clean (0 warnings); Rust tests for validation (8 refusals), round-trip and backward compatibility.
- **Not verified:** screenshots not looked at (pixel icons, silhouettes, tint in the light theme); animations checked by name only, not in motion; no real phone, keyboard or notch. One Rust test failed once in a first full run and passed 3 times after; not identified. After reload, archived inter-bot exchanges show as plain "Ask…" lines; not checked whether this predates step 8.

## 2026-12-18 — 0.6.0: judge answers in JSON only (branch judge-retry merged)
- **Done:** `judge-retry` merged into `ui-0.6.0` (`3dca7c1`): `663becc` one retry on an unreadable or incomplete answer, excerpt in the reason and the log; `0e0a813` reproduction harness (`judge::harness`, ignored live test); `fd592dc` the judge is told in the system prompt and at the end of each request to answer with one line of valid JSON, no tools, no XML.
- **Cause:** the judge sometimes imitated a tool call in XML (`<invoke name="...">`) instead of the JSON: 23 of 67 calls (34 %). Not quoting, not the 1000-character cut, not parallel calls.
- **Choices:** force the format rather than parse the XML (user's choice); the retry stays as a safety net; `claude --json-schema` set aside.
- **Verified:** 60 live calls, 0 unreadable, same decisions; after the merge: no conflict, fmt, clippy (0 warnings), cargo test workspace 432 passed, 0 failed, 1 ignored (the live test).
- **Not verified:** the judge in real service.

## 2026-12-18 — 0.6.0: exchanges with other bots survive a reload
- **Done:** `c0eda85`, `6a1174d`, `4e4fc98`, `f56970a`, `40c5090`. The events of consulted bots (ask, subagent, nested) were dropped from the journal at the end of the turn; they are now stored per first-level call in a new `traces` table (bot, appearance at the time, start and end in ms, the `delegated` events) and given back by `conversation.open` (`traces`, plus `running` with the start of calls under way). The UI replays them through the same code as live events, so the folded line and the opened timeline are the same before and after a reload. A call kept before traces gets a minimal exchange (request and answer). A delegation call is shown once, by the exchange line, background asks included (ticket and state on that line). The folded line shows "Done · N s".
- **Choices:** traces are only sent when a conversation is opened, not in the list; a deleted bot is drawn with the appearance kept in its trace; no duration or level on reasoning (user's choice).
- **Verified:** fmt, clippy (0 warnings), cargo test workspace 437 passed, 0 failed, 1 ignored; `bun run check`, 158 unit tests, build; e2e 66/66 (`e2e/archived-reload.spec.ts`: real `page.reload()` on desktop and phone, old conversation without trace, reload during a call and during a permission request; `e2e/background.spec.ts`). Screenshots after reload in `specs/0.6.0-design/shots/reload/`.
- **Not verified:** screenshots not looked at (a few pixels differ on 2 or 3 images, cause unknown); no real phone or large database. Traces are not in `veloce export`/`import`; events lost to the 1 MB journal limit are not in the trace; the token line under the main reply still disappears after a reload (older issue).

## 2026-12-18 — 0.6.0: pixel icons in the desktop sidebar, ⤢/⤡ prompt key
- **Done:** the desktop sidebar (open and folded rail) draws the same 16×16 pixel icons as the mobile dock (Chats, Bots, Settings); the thin-line icons are gone from the sidebar. The prompt's enlarge key draws ⤢ (arrows out) and ⤡ (arrows in) instead of a chevron that looked like Send's arrow. In the rail, only the label is hidden (the old rule hid every `span`).
- **Choices:** the pending dot stays on the mobile dock only (the desktop has the amber banner). The bell in that banner keeps its line icon: it is in the panel, not the sidebar.
- **Verified:** `e2e/icons.spec.ts` (4 tests, dark and light): 3 icons of 16×16 at whole-pixel positions, crisp edges, same squares as the dock, centred on the label (±1 px) and in the rail link (±0.5 px), colour = link colour at rest, on hover and active; ⤢ then ⤡, unlike Send. svelte-check 0 errors, 158 unit tests, 70/70 e2e. Screenshots: `specs/0.6.0-design/shots/icons/` (28, with ×4 zooms).
- **Not verified:** screenshots not looked at by eye; no real phone.

## 2026-12-18 — Prepare version 0.6.0
- **Done:** version 0.6.0 in `Cargo.toml` and `Cargo.lock`; `ui-0.6.0` fast-forwarded into `master`. Lighter ⤢/⤡ arrows (`e4848ee`, the user's grid). 0.5.0 was never published: the 0.6.0 notes hold both.
- **Not verified:** the new ⤢/⤡ grid has not been looked at by eye; the update from the web app (to be tried by the user on the published release).

## 2026-12-18 — 0.6.1: updates are looked for more often (branch update-check)
- **Done:** `54c8e57` (server), `200fb94` (UI). The server looks every hour (was 6 h). `update.check` takes an optional `quiet`: limited to one real request to the release source per 10 minutes (`CHECK_AT_MOST`, `tokio::time::Instant` kept in `State`), the known status otherwise, and a failure shown is kept. Without `quiet` (someone asked) the limit is ignored and the failure is forgotten, as before. The page calls `update.check {quiet: true}` at each ready (open, F5, reconnection) when allowed, and falls back on `update.status` if that fails. Settings: a small "Check for updates" key near the version, busy during the call, then "Up to date (x)" or "Version x is available" (the bar's Update button follows by itself); errors through `showError`. fr and en. `docs/PROTOCOL.md` updated.
- **Choices:** the hourly background look is not limited (a window opened just before would otherwise make it skip an hour) but it counts for the limit of the quiet checks. The time is taken before asking, so two windows opening together ask once; an error gives it back, so a network failure does not block retries for 10 minutes. Version in `Cargo.toml` and release notes untouched.
- **Verified:** 5 new Rust tests in `updates_tests.rs` (1 request for 2 quiet checks 1 min apart, 2 after 10 min; a check asked for always passes and counts; an error is not a check; quiet keeps a failure; the loop looks again after 1 h even after a quiet check); 3 unit tests (`update.test.ts`); 1 e2e (quiet check at load, Settings key, both answers, Update button appearing) with the existing fake server now answering `update.check`. fmt, clippy 0 warnings, `bun run check` 0/0, 161 unit tests, e2e 71/71, release build musl OK, cargo test workspace 442 passed.
- **Not verified:** against a real release source (only the fake `System`); a real release published while a page is open; the key on a phone.
- **Known flake:** `apply::tests::launching_prepares_everything_and_undoes_it_when_the_helper_cannot_start` failed once in the full run ("downloaded binary does not start"), then passed 3 of 3 runs; unrelated to this change (probably running a freshly written script while other tests run).
- **Judge mark (0.6.1):** the long text "Checked automatically" overflowed the title of a tool call on a phone. It is now a 16×16 pixel icon in the header: ✓ (accent) judge sure, ? (amber) doubt, ✗ (danger) doubt then refused; the old text is its `aria-label` and `title` (new text for the refusal, fr/en); the title now truncates with an ellipsis. Tests in `e2e/icons.spec.ts` (6, dark and light, 1280×800 and 390×780: right icon, label, colour, no overlap); shots in `specs/0.6.0-design/shots/judge-icons/`. Not verified: the judge itself (verdicts are injected in the e2e), shots not looked at by eye.

## 2026-12-18 — Prepare version 0.6.1
- **Done:** version 0.6.1; `update-check` (hourly and on-load update checks, Check for updates key, judge marks ✓ ? ✗) fast-forwarded into `master`.
- **Verified:** cargo test --workspace and the release build on this commit.
- **Not verified:** full e2e pass skipped on the release commit (run by orion on 797236d: 77/77); the update from the web app, to be tried by the user.

## 2026-12-18 — 0.6.2: floating island top bar, crisp companions in the calls bar
- **Done:** the top bar of every screen is a floating island (mobile: 16 px from the edges; desktop: on the 780 px column), with a fade instead of a hard line, compaction on scroll (24 px, 10 px hysteresis), a status on the right only when it means something (working, approval, offline + retry), and an info card (bot, model, full folder, Copy) on the chat screen. The "N requests" banner is a detached pill; the reconnect banner is gone (the island shows it). No back key on the desktop chat. Companions drawn at 12 px (1:1) in the calls bar, list, popup, archived calls, island and info card; the stacked chips overlap by 4 px, never on the face.
- **Choices:** built by three subagents in parallel (base, chat, shell); the drag-and-drop overlay is above the island; modals are top-layer dialogs.
- **Verified:** svelte-check 0 errors, 164 unit tests, build.
- **Not verified:** no e2e (asked by the user; `reconnect.spec.ts` looks for the old banner and will fail), nothing looked at on screen; on a 390 px phone, Chats overflows when Processes and Update show together.
- **Compaction shown (`44640de`):** a new `Compacting { id }` event is sent when a summary is about to be made (`Archive::needs_compaction`, same rule as `compact`, extracted into `cut`). The UI marks the turn and shows "Compacting the conversation…" (fr/en) instead of "*bot* is thinking…"; any next event of the turn clears it. The journal ignores it (live only). Verified: cargo check, svelte-check, build; no test (asked by the user), not seen on screen.

## 2026-12-18 — Prepare version 0.6.2
- **Done:** version 0.6.2; `topbar-0.6.2` (floating island, companions at 12 px in the calls bar, compaction shown) fast-forwarded into `master`.
- **Verified:** cargo check, svelte-check, build on this commit (light validation asked by the user).
- **Not verified:** no cargo test and no e2e on this version (`reconnect.spec.ts` is known to be obsolete); nothing looked at on screen.

## 2026-12-18 — 0.6.3: two-island sidebar, learning cartridges
- **Island title (`59dddda`, `61d62ff`):** no hover background at all on the island title (it stuck after a tap on phones and looked like a second background).
- **Calls bar (`d0a8652`):** companions side by side with a 3 px gap, no overlap.
- **Sidebar and cartridge (`b6cd535`):** desktop sidebar (>= 800 px) as two islands (identity, + New chat, navigation / recent chats in mini-LCD frames with running and approval dots, processes and update at the bottom), folded rail likewise (52 px kept). `Event::Learned` now also carries `tool`, `subject` (whole) and `result` (`serde(default)`); new `LearnedCard.svelte` (memory / skill / improvement, drawer with Copy, one-shot sparkles only for live events, off with reduced motion); `learned.ts` reads the old summary format. Not done: learned events are still not journaled (lost after F5, backlog); "new skill" vs "skill updated" not distinguishable; 6 px gap between cartridges not applied.

## 2026-12-18 — Prepare version 0.6.3
- **Verified:** cargo check, svelte-check, build on this commit (light validation asked by the user).
- **Not verified:** no cargo test, no e2e; nothing looked at on screen, mobile included.

## 2026-12-18 — 0.6.4: memory calls as cartridges, folded rail
- **Cartridge for direct calls:** a successful `memory_save` / `skill_write` tool call (not delegated, not waiting for approval) is drawn as a `LearnedCard` instead of a `ToolTrace` (`learnedCall` in `routes/chat/learned.ts`). Tool blocks are in the history, so these cards survive F5; the reflection's `Learned` events still do not (backlog).
- **Folded rail:** gap to the panel like the open sidebar, 36 px square keys, active tab and current chat filled emerald.
- **Verified:** cargo check, svelte-check, build. **Not verified:** no test, nothing looked at on screen.

## 2026-12-18 — 0.6.5: Pixel cartridges for every tool, sidebar polish
- **One component for the thread:** `routes/chat/Cartouche.svelte` draws every tool call (`ToolTrace`), every call to another bot (`ArchivedCall`) and the reflection's `Learned` events. `LearnedCard.svelte` and `learnedCall` are gone. States: running (calm pixel bars), done, error / refused (coral); drawer with the details and Copy.
- **Registry:** `routes/chat/toolkit.ts` maps the 24 tools (and a fallback) to 8 colour families (`--tool-*` tokens, both themes), a 16×16 pixel icon (`tool-*` in `PixelIcon`), a variant (`danger` for `memory_forget` / `bot_retire`, `quiet` for `pass`) and a live-only celebration (`memory_save`, `skill_write`, `bot_create`, `bot_configure`). `baseName` folds MCP names (`mcp__veloce__read` reads as "Read a file", also in `lastChange`); `cleanText` drops raw tool names left in old texts.
- **Celebration:** played once, only when the result arrives live (`liveAtMount` captured with `untrack`), never after F5; off under reduced motion.
- **Sidebar:** folded rail 56 px (`--sidebar-rail`), the selected chat square no longer clipped (island padding 6 px + 3 px list padding); no hover backgrounds; active tab tint 12 % dark / 10 % light; status dot shown in the rail; compact Processes / Update keys.
- **Kept:** `Reasoning` unchanged; `ask` / `subagent` data and F5 rehydration unchanged; a cancelled bot call still says "Not finished".
- **Verified:** svelte-check, UI build. **Not verified:** no test, nothing looked at on screen.

## 2026-12-18 — 0.6.6: reasoning as a cartridge
- **Reasoning:** `routes/chat/Reasoning.svelte` now draws a `Cartouche` (family `other`, neutral grey) with the bot's 12 px avatar on the mini-screen (the recorded `look` for a deleted bot, as `ArchivedCall`), "Thinking" plus the thought's first line, `running` while live, the full Markdown in the drawer. `TurnView` passes `bot` and `look`. `Disclosure.svelte` is now unused (kept).
- **Verified:** svelte-check, UI build. **Not verified:** no test, nothing looked at on screen.
- **Error mark:** a cartridge in error shows the coral pixel `cross` (label kept for screen readers and as a tooltip) instead of the word "Error"; "Refused" stays as text.

## 2026-12-18 — 0.7.0: reliability, writing, plan mode
Plan: `specs/0.7.0-plan.md`, in three blocks, each closed by a full test pass.
- **Block 1, reliability:** the `smart` judge checked in real use (the judge bug is off the backlog). After F5, tokens/cost lines and learned cartridges come back (`notes` table, `6ca52bd`); traces and notes are in `Dump` (`spill_traces`, `4d80118`); flaky apply test fixed (ETXTBSY, retry up to 1 s, `5baf2d2`); 12 e2e specs brought up to date (`9cc5acb`). Verified: cargo test 451, e2e 77/77.
- **Block 2, writing:** code blocks with a header bar and Copy (`1513003`); `@` completes files of the folder (`fs.complete`, off the server thread) and `/` the skills (`skill.list`; a `/name` message asks the model to load it) (`11da393`, `779c244`); `show_image(path, caption?)` shows a PNG/JPEG/GIF/WebP of the folder in the thread, under the rules of `read`, type from the content, never SVG, 10 MB at most, served as an attachment with `nosniff`, not for subagents nor consulted bots (`945af54`, spec `specs/0.7.0-images.md`). Verified: cargo test 471, e2e 80/80.
- **Block 3, plan mode** (spec `specs/0.7.0-plan-mode.md`): the human turns it on ("Plan" key, `/plan`); write tools are removed and refused by an allow-list before any rule, profile or judge, shell read-only (strict heuristic, no sandbox), lent to consulted bots and subagents (`10366eb`). `present_plan` writes `<project>/.veloce/plans/<date>-<slug>.md` (no link followed) and ends the turn; `plan.approve` (latest version, no turn running) sends "Plan approved: carry it out (<path>)."; a reminder line gives the path while it runs; `plan_done` reports, `plan.finish` closes; no automatic restart; push on plan ready / report ready; state in the export, not the file (`50efa53`, `a93f2c1`). UI: `PlanCard`, design tokens only (`615c6fe`). Verified: cargo test 503, svelte-check 0, vitest 210/210, e2e 83/83.
- **Bot documents (`ed340e9`):** `docs/LLM.md` split into `docs/llm/veloce.md` (entry point and index), `veloce-config.md`, `veloce-tools.md`, `veloce-cli.md`, `veloce-web.md`, plus `PROTOCOL.md` as `veloce-protocol.md`; all six written to `~/.veloce/docs/` (never deleting a file of the human), `veloce docs` prints them all. New sections: plan mode, spending limits, notifications, `/skill`. The approval message is in English. Verified: cargo test 504, e2e 83/83.
- **Known limits:** an 0.7.0 export does not import into 0.6.x; plan files are not exported; images shown by `show_image` are exported since 0.9.0 (see below), earlier ones are not; a plan abandoned by turning the mode on again shows nothing; a change made on another device shows at the next event or after F5; an `ask` with `wait: false` still running at approval may write.
- **Not verified:** nothing tried with a real model (end of turn after `present_plan` first), nothing looked at on screen, a `deny` rule on `read` applied to `show_image`, a real `export`/`import`, whether a bot starts with `veloce.md` and then opens the right document.
- **Generated TypeScript types:** `Event.ts` had been edited by hand in `b6cd535`, and every `cargo test` silently rewrote `apps/ui/src/lib/proto/`. Now committed as generated (`02cdde9`), and `cargo test` no longer writes there: `bindings::the_typescript_bindings_are_up_to_date` fails on a differing, missing or orphan file, or a type left out of the list; `UPDATE_BINDINGS=1 cargo test -p veloce-proto bindings` rewrites them. Verified: cargo test 468 (37 export tests replaced by one), svelte-check 0, vitest 210/210, e2e 83/83.

## 2026-12-19 — 0.7.1: plan mode without lock, violet focus
- **Plan mode toggle:** the "Plan" key is gone from the composer. Plan mode is a checkable "Plan mode" line in the + menu, or `/plan`: alone it toggles, `/plan text` turns it on, then sends the text.
- **Violet focus:** no pill, no permanent border. In plan mode only the focus ring of the message box changes (`--plan-focus`, soft violet, light and dark themes) and the placeholder.
- **No lock on the server:** `TOOLS`, `offered`, `allows` and `REFUSED` are removed from `plan.rs`, and `Policy::reads_only` from `veloce-policy`. All tools are offered and the permissions of the active profile apply, as outside plan mode.
- **Instruction instead:** `NOTE` now tells the bot not to implement anything and not to change the project. `present_plan` is still offered only in plan mode.
- **Docs:** `docs/llm/veloce-tools.md` updated (no lock, active profile, do not implement).
- **Verified:** full pass on `9ae2677`: fmt, clippy, cargo test 469, svelte-check 0, vitest, e2e 85/85, musl release build (`veloce 0.7.1`); screenshots of the composer checked by the human.
- **Not verified:** nothing tried with a real model.

## 2026-12-19 — 0.8.0: bot questions, goal mode, MCP
Plan: `.veloce/plans/2026-12-19-veloce-0-8-0-questions-des-bots-l-humain-puis-mo.md`, in three blocks, each closed by a full test pass. Code in `7cade11`.
- **Block 1, `ask_user`:** 1 to 5 questions, 8 choices at most, five kinds (single, multi, confirm, text, number), "Other…" and "Decide for me"; same path as `present_plan`, answered with `question.answer`; "Waiting for your answer" state (`awaiting_answer`, computed in the `SELECT` from the last unanswered `ask_user`) and a push notification. Tried for real by the human: the five kinds and the push.
- **Block 2, goal mode** (spec `specs/0.8.0-goal.md`): `/goal` or the + menu opens the Goal window; the server starts the bot again after each turn until `goal_done(report)`; stops on turns (20 by default), duration, a required spending cap, 3 errors in a row, a message or Stop; a question or a permission pauses it, a server restart pauses it (`pause_goals`); `goal_state` column; `GoalBar` and `GoalCard`. "Approve as goal" approves a plan and starts the goal atomically; `plan_done` closes both. "Waiting for your answer" is hidden while a turn runs (UI only).
- **Block 3, MCP** (spec `specs/0.8.0-mcp.md`, steps 0 to 11): new crate `veloce-mcp` on `rmcp` (stdio, streamable HTTP, fixed token, OAuth with PKCE, tokens 0600, one refresh at a time, revocation); `[mcp.<name>]` config and `mcp` per bot, under the ceiling; `Access::External` in `veloce-policy` (deny → ask → allow → profile, rule per server or tool); `GET /api/mcp/oauth/callback` with a single-use state, or a pasted address without `public_url`; RPC `mcp.list/get/save/test/delete/enable` (`toml_edit`, secrets out of `config.toml`); Settings › MCP page, bot editor, "Always allow"; subagents get no MCP tool; `docs/llm/veloce-mcp.md`. `rmcp` adds about 2.7 MB.
- **Verified:** full pass on the block 3 code: fmt, cargo test 641 (1 ignored), svelte-check 0, vitest 292, e2e 118 (2 ignored), UI build; the block 3 binary has run on the human's server since 19/12 21:26.
- **Not verified:** step 12, real use with a stdio server, an HTTP server with a fixed token and a real model (postponed by the human); a real OAuth provider; `ask_user` on two devices and offline; the ceiling with subagents and a real subscription limit for goals. The release binary is 22.6 MB, about 4.5 MB more than measured with `rmcp` alone: not looked into.
- **Known limits:** "Waiting for your answer" is only fixed in the UI (the answer is written at the end of the turn); `mcp.delete` does not clean bots of other projects; an "Always allow" rule applies from the next turn.

## 2026-12-19 — 0.8.1: goal card in the thread
0.8.0 was not published; 0.8.1 ships it with this change. Code in `a04a1e5`, `cba3f8b`.
- The "Goal reached" card no longer sticks to the bottom: it is anchored in the thread by counting turns from the objective (`goals.ts`), and scrolls with it. Pixel tick; pixel confetti (`Confetti.svelte`) only when the goal ends live, not on reload nor with reduced motion.
- **Verified:** full test pass on the release commit (see `ops/full-tests/summary`).

## 2026-12-19 — 0.8.2: confetti on confirmation
- The confetti of a goal burst when the human confirms it ("Goal reached" button, `GoalCard.svelte`), no longer when the bot reports. The live detection (`celebrates`, `ChatView.cheer`) is gone. e2e `goal.spec.ts` checks no confetti on the report, one burst on the click.
- **Verified:** full test pass on the release commit (see `ops/full-tests/summary`).

## 0.9.0 — block 2: `smart` judge
- `/tmp` is a work area (`Policy.scratch`: read allowed, write from `auto`; secrets, git/Veloce config and rules still apply; links out of `/tmp` are asked); judge request cut at 2000 chars (`MAX_REQUEST`); `PROMPT` says what is normal in `/tmp`; a bot called by `ask` is judged on the human's request (`Agent.judged_on`, also along a chain).

## 0.9.0 — block 0: corrections
- "Waiting for your answer" no longer shows during the turn that follows the human's reply (`Hub::stated` takes it from the live status for an open conversation); a bot citing a deleted MCP server is usable: the server is ignored and one `Warning` is sent at its first turn (`Team::agent`, `Agent.warnings`); editing a bot with an unknown server is still an error.

## 0.9.0 — block 1, part B: `show_html`
- **Done:** `show_html(name, path | content)` (one of the two, UTF-8, 2 MB at most; `path` under the rules of `read`; not for subagents nor consulted bots) stores the page in the attachment cache with the type `application/vnd.veloce.artifact`, which an upload can never get (`Upload::finish_as`); result `Shown to the user: <name> (artifact <id>)`. `GET /api/artifacts/<id>[?download=1]` (cookie) serves only artifacts, with `Content-Security-Policy: sandbox allow-scripts; default-src 'none'; …` (kept by `secured`, which only adds the interface's policy when none is set); an artifact asked through `/api/attachments` stays a download. UI: `ArtifactCard` (iframe `sandbox="allow-scripts"`, `src`, no `allow-same-origin`; name, `vN`, Full screen / Open in a tab / Download), versions counted by the UI from the thread (`artifacts()` in `shown.ts`), an older one is folded and says "replaced by vN".
- **Verified:** cargo test and clippy, svelte-check, vitest, e2e `artifacts` (escape attempts: fetch, parent.document, localStorage, document.cookie, origin, in the frame and on the route alone; card, v2, keys, reload) and `images`.
- **Limits:** the same bytes uploaded as an attachment take the meta of the latest writer (content-addressed cache), so an artifact whose bytes are uploaded later stops being one; Full screen uses the browser's fullscreen on the frame (not tried on a phone); `location.origin` of a sandboxed page still shows the URL's origin in Chromium, `self.origin` is `null`. Export/import (part C) and EXIF (part A) not done.

## 0.9.0 — block 1, part A: shown images without metadata
- **Done:** `show_image` copies the image to the cache without metadata (`crates/veloce-core/src/strip.rs`, no dependency): JPEG without APP1 (Exif, XMP), PNG without `eXIf`/`tEXt`/`zTXt`/`iTXt` and nothing after `IEND`, WebP without `EXIF`/`XMP ` with the VP8X flags cleared and the RIFF size rewritten, GIF as is. A file that does not read as the format its first bytes announce (cut, no scan, no `IEND`, bad chunk length) is refused with "malformed <format> (<why>)"; it is never copied as is.
- **Verified:** Rust tests in `tests/images.rs` (one image per format with metadata: the output is byte for byte the image without it; WebP size and flags; cut images refused for the four formats).
- **Limits:** only the listed segments go: other JPEG APP segments (APP13 IPTC, APP2 ICC, comments) and PNG `tIME` stay; checksums (PNG CRC) are not verified; images already in the cache (shown before this change) keep their metadata; nothing decoded by a real decoder (no image library), the e2e `images` uses a real PNG.

## 0.9.0 — block 1, part C: shown images and artifacts in the export
- **Done:** `Dump.files` (`DumpFile {id, name, kind: image|artifact, data: base64}`, `serde(default, skip_serializing_if)`) holds the files cited by the `show_image` / `show_html` results of the exported conversations (`images::cited` reads the result text; `data::shown_files`). A backup (`Export::backup(global, store, attachments)`) fills it; a file gone from the cache is skipped. `Import::apply(global, store, attachments)` puts back each file of a backup under the same id (artifacts keep the `application/vnd.veloce.artifact` type, so `/api/artifacts/<id>` serves them). Packs carry none: `owned_by` clears it and only a backup restores files.
- **Checked at import:** the id must be the SHA-256 of the content; an `image` must read as PNG/JPEG/GIF/WebP and be 10 MB at most; an `artifact` must be UTF-8 and 2 MB at most. A file that fails is left out without refusing the import.
- **Verified:** tests in `tests/data.rs`: export, empty base, import, image and artifact found again in the cache; uncited and missing files left out; a file lying about its id refused; a crafted pack carrying a file puts nothing back.
- **Limits:** the exports get bigger (base64 of every shown file; the whole export stays under 500 MB or is refused at read); an export from before this carries no file ("Image no longer available" stays for those); the plan files are still not exported; `restore_file` does not strip metadata again (the files were stripped when shown, from this version on).

## 2026-12-20 — 0.9.0: release
- Version 0.9.0: `smart` judge revised (block 2), corrections (block 0), `ask_user` preferred to questions in plain text (block 3, `b33983c`), `show_html` artifacts, shown images without metadata, shown files in the export (block 1). Scheduled tasks (crons) left for later.
- **Verified:** full test pass on the release commit (see `ops/full-tests/summary`).
- **Not verified:** nothing tried with a real model (judge, `ask_user` wording, `show_html`); no phone, no Safari/iPhone.

## 2026-12-20 — 0.9.1: no "Open in a tab" in the installed application
- In the application on the home screen, the link to a tab opened the browser, which is not paired (401). The key is hidden there (`installed()` in `lib/pwa.ts`, now shared with `push.ts`); Full screen and Download stay.
- **Verified:** e2e `artifacts.spec.ts` (new test with `navigator.standalone`, fails without the fix) and `images.spec.ts`; svelte-check, vitest.
- **Not verified:** on a real phone; Android `display-mode: standalone` only through the shared function.

## 2026-12-20 — 0.9.1: image viewer
- A full-screen viewer (`lib/ui/ImageViewer.svelte`, maths in `lib/ui/viewer.ts`) replaces the `Modal` for the images shown by a bot (`ShownImage`) and those sent by the human (`UserFiles`). Zoom 1× to 8×, the image cannot leave the screen. Wheel and pinch zoom around the cursor or fingers; drag to move; double click or double tap: ×2.5 at the point, and back; `+`, `-`, `0`, arrows, Escape; pull down to close, swipe sideways to change image when fitted. No dependency.
- **Navigation:** the images of the open conversation, in the order of the thread (`routes/chat/gallery.ts`, one viewer in `Thread`, offered to the thumbnails by a context; outside the thread, e.g. the popup of the calls, an image opens alone). `show_html` and `AttachmentList` (before sending) unchanged.
- **Back key:** opening adds one history entry; Back (or a normal close, through `history.back()`) fires `popstate`, which closes: the conversation is not left. Focus goes back to the thumbnail of the image that was on screen.
- **CSP:** the transform is set with the `style:` directive (CSSOM, no `style` attribute in the markup); the dialog is a native `<dialog>`; no inline script. Reduced motion: no animation (switched off in `app.css`).
- `Button` accepts `download` (Download of the viewer: images are served inline).
- **Verified:** vitest (311 passed, `viewer.test.ts` new), svelte-check 0 errors, e2e `viewer.spec.ts` (desktop and phone: double click, wheel, `0`, next image, Back, Escape, focus), `images`, `artifacts` (9 passed). `png()` of the e2e moved to `e2e/png.ts`.
- **Not verified:** real pinch, swipe and pull-down (Playwright does not simulate them); iPhone/Safari (gestures, `overscroll-behavior`); the Back key on a real phone; the Download key (attribute only); a very large image; the full e2e pass.

## 2026-12-20 — 0.9.1: no rail in a call between bots
- The grey vertical line on the left of an opened call between bots (`.rail` in `TurnView.svelte`, also used by the calls card above the prompt) is gone, with its left padding; the class stays (`CallsPopup` styles its body with it).
- **Verified:** svelte-check, vitest, e2e `chat-mockup.spec.ts`.
- **Not verified:** the card above the prompt, by eye.

## 2026-12-20 — 0.9.1: release
- Version 0.9.1: image viewer, no "Open in a tab" in the installed application, no rail in a call between bots.
- **Verified:** full test pass on the release commit (see `ops/full-tests-0.9.1/summary`).
- **Not verified:** real gestures and the Back key on a phone, iPhone/Safari.

## 2026-12-20 — 0.9.2: built-in docs for bots (version 0.9.2)
- `veloce-basics`: a section on `ask_user`, plan mode and goal mode, pointing to `veloce-tools.md`.
- `veloce-team`: a bot called by `ask` has no `ask_user`, `present_plan`, `plan_done`, `goal_done`; it says so in its answer.
- `veloce.md`: the table lists `show_html` and `ask_user` for `veloce-tools.md`.
- **Verified:** `cargo test -p veloce-core` (lib, skills, builtin).
- **Not verified:** how real models use the new lines.

## 2026-12-21 — 0.10.0: daily fixes, provider connections, claude install, terminal output
- **Block 1:** processes panel shows only running processes (no Run again / Clear); Rename button in the chat header; `job stop` stops an `ask` of the current turn (not one started in an earlier turn: backlog); thinking parts of an assistant message are put before its text on reload (`transcript.ts`).
- **Block 2:** RPC `providers.status` and `providers.install` (any paired device, refused to bots); `veloce install claude` (official installer, HTTPS, `~/.local/bin`, no `sudo`, `--force`); state badges and Install button in Settings › Providers; `veloce login` without argument lists connections; `doctor`, `login` and the app share one check module.
- **Block 3:** `apps/veloce/src/out.rs` (✓ ! ✗, colors only on a terminal without `NO_COLOR`, aligned columns) used by `doctor`, `login`, `service status`, `provider list`, `bot list`, `conv`, `memory list`, `export`, `import`; `--json` unchanged. `config.toml`: unknown fields are ignored with a warning (`serde_ignored`, `Config.warnings`), shown by `doctor` and on `serve` stderr; type errors stay errors; `mcp.save` stays strict. Installer test variables only read in debug builds.
- **Verified:** full pass (`ops/full-tests-0.10.0-b3`): fmt, clippy, 707 Rust tests, vitest 316, svelte-check 0 errors, e2e 129 passed / 2 skipped, musl release build.
- **Not verified:** a real download from claude.ai; colors in a real terminal; `serve` with an unknown field (only `doctor` is tested); thinking order on a phone. If `~/.local/bin` is not in the service PATH, the install succeeds but the state stays "program missing".

## 2026-12-21 — 0.11.0: overview page, web tools
- **Step 1, overview:** "Vue d'ensemble" tab before "Discussions", every bot live (`crates/veloce-core/src/pulse.rs`, RPC `overview.subscribe`), Allow/Deny on the page, an approved plan no longer shown as waiting. Read/unread shared across devices (`conversation.read`, columns `read_at` and `turn_ended_at`, unread dot in the list).
- **Step 2, web tools:** `http_fetch` gives Markdown of the main part (`format` markdown/raw, pieces of 12 000 characters with `offset`, cache, 5 MB at most, redirects followed on the same host only, `data:` images reduced to `![image]`). Private, local and reserved addresses refused after DNS, the checked address is the one connected to, no proxy. `web_search`: Exa MCP without a key (4 requests per 30 s for all bots, one retry on a limit), DuckDuckGo as fallback, `[search] provider = exa|duckduckgo|none`. Network free in auto, judged in smart, asked in strict.
- **Smaller:** `send_file` (100 MB, single files, not in exports, HTML/SVG served as downloads); a "Nom" field when creating a conversation instead of Rename in the chat; bot filter with `Picker`; goal card after the last turn with `goal_done`/`plan_done`; free color and 8 characters in the bot editor; sidebar squares 30 px; pixel art drawn with whole device pixels per cell at any zoom (`lib/ui/pixels.svelte.ts`), eyes moving by whole cells.
- **Verified:** fmt, clippy `-D warnings`, 768 Rust tests (2 ignored, real network), vitest 337, svelte-check 0 errors, e2e 136 passed / 2 skipped after a fix (the hidden free-color field was 14px on phones, now 16px), musl release build.
- **Downgrade:** 0.10.0 can still write to a 0.11.0 database (the two new columns are nullable, 0.10.0 names its columns); checked with its statements on a copy.
- **Not verified:** a real fallback from Exa to DuckDuckGo and several bots searching at once (fake servers only); Exa's real free limit; `send_file` with a real `claude`; renders on iPhone/Safari.

## 2026-12-22 — 0.11.0: a role for each bot
- `role` in `BotSpec` (optional, `role = "Lead Dev"` in `bots/<bot>.toml`, not written when empty). Trimmed, one line, 40 characters at most (`serve/bots.rs`). A "Rôle" field in the bot editor; shown after the name in the bot list, the chat header of each turn, the overview cards, the bot tiles of a new conversation and the tooltip of the sidebar squares. The list of bots that `ask` gives now reads `- name (role): first line of the persona`.
- **Downgrade:** 0.10.0 refuses unknown fields in bot files: before going back, run `sed -i '/^role = /d' ~/.veloce/bots/*.toml`. Bots without a role are not concerned.
- Verified: Rust tests of veloce-core, veloce and veloce-memory, clippy `-D warnings`, fmt, svelte-check, vitest 338, e2e `bots`, `bots-look`, `app-mockup` (the phone grid test now centers the grid first: the new field pushed it under the top bar).

## 2026-12-22 — 0.12: connectors `mistral` and `mistral-vibe`
- **`mistral`:** the Mistral API as a built-in connector (kind `openai`, `MISTRAL_API_KEY`), reading thinking and text content parts.
- **`mistral-vibe`:** a provider on the installed `vibe-acp` (ACP over stdio), signed in with the Vibe subscription: no API key to paste. A process and its session are kept per conversation; tools go through the MCP bridge of Veloce with their own timeout (Vibe's default minute would cut long tools); notes added to the last message do not end the session.
- **App:** `veloce login mistral-vibe` (`vibe --setup`, own `VIBE_HOME`, device flow), `veloce install vibe` and `providers.install` for it (installer of Mistral, HTTPS, `uv`, no `sudo`; an exit code 1 of its script is tolerated when `vibe` and `vibe-acp` are there, as it reports a `PATH` without `~/.local/bin` that way); state from the files of `VIBE_HOME` (never read); `allowance` in `providers.status` (`/usage` through a short-lived `vibe-acp`, cached 10 minutes, in the background). The texts of `install`, `doctor` and `login` name the right program.
- **Real test (2026-12-22, mistral-5-0-nano):** `mistral-vibe` ran `shell` through the bridge and answered; `mistral` answered with thinking + text parts. Two bugs found and fixed on the way: Vibe's 24 h MCP tool cache (one fingerprint per tool set, `9a1adfa`) and nano calling Vibe's disabled `bash` (tool names in the first message, `05f1541`). About 12 model calls in all.
- **Not verified:** which allowance `mistral-vibe` calls draw on: the human observes API usage rather than the Vibe subscription quota; investigation is postponed until after the release. Several `vibe-acp` starting at once with real Vibe are not tried either.

## 2026-12-22 — 0.12.0: release
- Version 0.12.0: connectors `mistral` and `mistral-vibe`, with sign-in, install and quota display in Settings › Providers. The release also ships the previously unreleased 0.11.0 changes: overview page, web tools, `send_file`, interface polish and bot roles.
- **Fixes after the real tests:** the Mistral API no longer receives `reasoning_content` in the history (422 `extra_forbidden`); the `mistral-vibe` MCP bridge serves every connection, so listing tools and calling them work in separate connections.
- **Verified:** full test pass on the release commit (see `ops/full-tests/summary`); targeted tests for the two fixes.
- **Not verified:** which allowance `mistral-vibe` consumes (API usage observed, to investigate later); several real `vibe-acp` at once; real Exa → DuckDuckGo fallback and iPhone/Safari for the 0.11.0 changes.

## 2026-12-22 — Reliability branch: durable tickets (cadrage)
- Branch fiabilite-tickets-durables from 01005c7 (0.12.0 released, master == origin). Approved plan: five blocks, heart = durable ask/subagent tickets; reuse tickets, overview, process registry and export/import; no parallel system. Nothing pushed without the human's explicit agreement.
- **Done (cadrage):** spec written at ../specs/fiabilite.md (states, owners, stop rights, restart behavior, permissions while away, proto/RPC/UI, room spending cap, restore proof); backlog of NOTES-athena.md audited by nova — 18 entries removed with evidence (judge JSON 0.6.0, traces in export 4d80118, processes panel 0.10.0, MCP 0.8.0, plan/goal modes, web tools 0.11.0, tolerant config 0.10.0, ...), doubtful ones kept and annotated.
- **In progress:** lot 2a (orion) — SQLite table tasks, TaskState/TaskInfo, Pulse.tasks, RPC task.list; lot 2b next: tickets outliving the calling turn in later.rs/agent.rs.
- **Not verified:** nothing of the branch yet; no test run on this branch so far.

## 2026-12-22 — Reliability branch, lot 2a: ticket registry (storage only)
- **Done (orion, commit 1521421):** table tasks in veloce.db (migration tested on an old database), TaskState (running/done/stopped/interrupted) and TaskInfo in veloce-proto, Pulse.tasks (left empty until 2b), TaskStore in veloce-core opened by main.rs::server() — every ticket still running at startup becomes interrupted, never replayed; numbering max(id)+1, never reused; input truncated to 2000 chars and never exposed in TaskInfo; RPC task.list with optional state filter; TS bindings regenerated.
- **Verified (athena, re-run on the branch):** veloce-memory tests/tasks 2/2, veloce-core tests/tasks 1/1, veloce bin 186/186 (incl. the task.list RPC test); orion proved the 13 veloce-core failures + the blocked parallel.rs test are pre-existing on clean HEAD (A/B stash comparison, identical sets). clippy --all-targets -D warnings and fmt clean (orion).
- **Not verified:** no real scenario yet (nothing writes tickets in production until lot 2b); UI untouched (lot 2c); the pre-existing core test failures are not fixed (out of scope).

## 2026-12-22 — Reliability branch, lot 2b: durable tickets outlive their turn (+ ticket-numbering collision fix)
- **Done (orion, commit 1184935):** TaskStore registry of running tickets (id → AbortHandle) in veloce-core; on a server (registry present + conversation origin) an ask/subagent with `wait:false` is durable — recorded in the tasks table, run on the runtime, outliving the calling turn, readable and stoppable/restartable from any turn of the conversation (`job`, `task.stop`, `task.restart`); its events reach the interfaces only while the calling turn runs, its answer is written in DB then delivered to the active turn or kept in `pending`; a background ticket's permission request is auto-refused at expiry when no turn can show it; `Pulse.tasks` filled from the registry; without a registry (CLI) nothing changes. Addendum: unified ticket numbering — `Store::insert_task` takes an explicit id, `TaskStore` counter started at `max_task_id()`, durable tickets and turn background commands draw from the same counter so they never share a number (subagent copies keep per-turn numbering, known limit). PROTOCOL.md updated (task methods, background asks, durable tickets, numbering).
- **Verified (orion):** cargo check, clippy (-p veloce-memory -p veloce-core -p veloce, --all-targets, -D warnings) and fmt --check clean, all cargo offline, no nice; veloce-memory `--test tasks` 2/2, veloce-core `--test tasks` 8/8 (incl. the non-collision test, with A/B proof: fails under the old per-turn numbering, passes with the fix), `--test shell_background` 4/4 (no regression without registry), app `--bin veloce tasks_` 2/2 incl. the RPC tests.
- **Not verified:** no real scenario on a running server yet; UI untouched (lot 2c); the 13 pre-existing core failures (judge/permissions family) + the hanging parallel test are still red on the branch, out of scope; lot 2a open doubts (CLI orphans interrupted only at next server start, ms vs seconds for created/ended, silent set_task_state on unknown id) still pending with athena.

## 2026-12-22 — Reliability branch, bloc 3: keep processes come back unknown after a server restart
- **Done (orion, commit 186063f):** ProcessState::Unknown in veloce-proto (TS bindings regenerated). At load, a process Running when the server went away becomes Unknown, not Stopped: it may have survived, and no process number is kept to prove otherwise. Unknown is never restarted automatically; an explicit restart (job, process.restart, UI panel) runs the recorded command again, and stop refuses an Unknown entry rather than claim a stop that cannot be signalled. Stopped keeps its meaning of explicit stops, whose semantics are unchanged. UI: the processes panel keeps running + unknown entries, labels the unknown state (i18n EN/FR) and offers Restart instead of Stop; the badge counts the panel list, `running` counts the truly running ones (UpdateButton warning unchanged in meaning). Descendance: deterministic test reproducing setsid + the server going away (runtime dropped, repo pattern): the group is killed, the setsid descendant survives. **Limit documented, not fixed:** no process number is kept by design (a number read back from a file may belong to anyone), and reaching a setsid descendant would need a cgroup per server, out of scope; on a brutal kill (SIGKILL) of the server no destructor runs and even the whole group survives, which is exactly what Unknown now reflects honestly.
- **Verified (orion):** cargo test --offline -p veloce-tools -p veloce-proto (45 + 3 passed; processes 10/10 incl. the rewritten restart test and the new setsid test), cargo check --offline --workspace --all-targets clean, clippy -p veloce-tools -p veloce-proto --all-targets -D warnings clean, fmt --check clean; UI: vitest targeted 3/3 then full 354/354 (38 files), svelte-check 0 errors 0 warnings. All cargo offline, no nice, no push.
- **Not verified:** no real scenario on a running server (real restart with a live keep process, panel rendering on a phone or browser); the setsid test models the server going away as a runtime drop, not a true SIGKILL; an Unknown entry stays in the panel until restarted or cleared by RPC (no Forget button in the panel).

## 2026-12-22 — Reliability branch, lot 2c: background tasks in the overview
- **Done (orion, commit dd22da0):** the overview page lists the durable tickets of every open conversation, from `Pulse.tasks`: number, target, duration, state, truncated one-line result (flagged when `is_error`), with Stop (`task.stop`) on running tickets and Restart (`task.restart`) on finished ones — restart replays the recorded input server-side, the interface never sends text to replay. RPC `task.stop`/`task.restart` typed in `methods.ts`; i18n EN/FR; refresh through the existing pulse notifications; proto bindings untouched.
- **Verified (athena, re-run on the branch):** vitest 353/353 (38 files, 13 new tests), svelte-check 0 errors 0 warnings.
- **Not verified:** real rendering on phone/browser; end-to-end against a server with real durable tickets (unit tests use a fake RPC client); `task.restart` not exercised end-to-end from the UI.

## 2026-12-22 — Reliability branch, bloc 4: costs per room and an optional ceiling per room
- **Done (orion, commit 986c89b):** usage grouped and filtered by `caller` (the bot that asked, for a delegated turn) next to room/conversation — `UsageFilter.caller` and `UsageKey::Caller` (veloce-memory), `--caller` and `--by caller` (`veloce usage`), `caller` filter and `by` key (`usage.summary`), and a "Group by" selector in Settings > Usage (bot and model, bot, model, provider, room, conversation, caller, day; i18n EN/FR). Optional ceiling per room: `room_microusd` (object room -> microdollars, or absent) in `spending.json`; `limits::reached` checks it before each billed model call of a turn whose origin has the room — room turns and the bots they lend to (`ask`, subagent inherit `origin`); once the room has spent that much in total (every call with a price, all time), the call is refused with a message naming the room (`core.limits.room`), like the turn/day limits; default: no ceiling. RPC `spending.get`/`set` gain `rooms_usd` (object room -> dollars or `null`; required in `set`, an empty object clears); Settings > Spending edits the per-room ceilings (add/remove rows, i18n EN/FR). PROTOCOL.md and the `veloce usage` doc line updated.
- **Verified (orion):** cargo test --offline -p veloce-memory (usage 5/5 incl. the new caller-filter and room-total tests), -p veloce-core --lib limits 4/4 (incl. the new room-ceiling unit test), --test usage 10/10 (incl. the new end-to-end test: two calls pass a 150-microdollar ceiling, the third is refused before it starts with the room named, a chat of the same bot is not stopped), --test limits 12/13 — the one failure (`past_a_limit_the_judge_allows_nothing_and_is_not_asked`) fails identically on clean HEAD (A/B stash proof), pre-existing judge family, out of scope; -p veloce-i18n catalogs 4/4; -p veloce --bin veloce 187/187 (incl. the spending RPC tests and the French-help test); cargo check --offline --workspace --all-targets clean, clippy -D warnings on the touched crates clean, fmt --check clean; UI: vitest 356/356 (38 files, 2 new helper tests), svelte-check 0 errors 0 warnings. All cargo offline, no nice, no push.
- **Not verified:** no real scenario on a running server (a real room turn hitting its ceiling; the settings screens rendered on a phone or browser). The room total is a SUM query before each billed call (no index on `usage.room`: fine at this scale, to watch if the table grows). Downgrade: an old server refuses a `spending.json` with `room_microusd` (unknown field) — billed calls are refused until the file is rewritten without it. A restarted durable ticket (`task.restart`) carries no room (the registry stores none), so its costs do not count toward the room ceiling. `rooms_usd` is required in `spending.set`: an older interface gets a clear refusal rather than silently clearing the ceilings.

## 2026-12-22 — Cronjobs branch: declarative cron jobs ([[cron]] TOML, croner, durable tickets), tasks 1-7
- **Done (orion, commits eef61a0, 2a63ca5, 6d4a17f, c7ebbdf, 6786783, 4f7c18a, 20325ae + this docs commit):** branch `cronjobs-tickets-durables` (from `fiabilite-tickets-durables`, base cd5a89f); approved plan at ../.veloce/plans/2026-12-22-cronjobs-dans-veloce-d-claration-toml-scheduler.md. Proto: `Overlap`/`CronSpec`/`CronJob`, `BotSpec.cron`, `TaskInfo` kind `cron` (eef61a0). Memory: `cronjobs` table, Store accessors, storage prunes (2a63ca5). Core: `cron.rs` (croner schedule math, TOML→DB sync, catch_up), `cron_tool.rs` (bot tool `cron`), Hub `run_cron`/`sync_cronjobs`/`run_due_crons` (c7ebbdf), then review fixes: dedicated conversations `cron: <name>`, TOML persistence of add/remove/enable, conditional message prune (4f7c18a). Serve: `cron.*` RPC (list/add/remove/enable/run, frozen contract) + due-jobs watcher, tick 30 s, in `listen()` (6786783). UI: Settings > CronJobs page, `cronjobs` store, typed `cron.*` methods, i18n EN/FR (20325ae; TS bindings written by hand, to be regenerated). Docs (this commit): PROTOCOL.md (cron.* methods + **Cron jobs** semantics, TaskInfo kind), veloce-config.md (`[[cron]]` section), veloce-tools.md (`cron` tool section), this entry.
- **Not verified (at the time; superseded by the phase 2 entry below: lock in 3a8a47d, bindings regenerated in 86a1644, fmt 3496804, clippy 6df4653):** phase 1 "blind" (human constraint) — no build, test, clippy, vitest or svelte-check run on this branch; `Cargo.lock` untouched; the cron code is unproven compiles (let-chains, croner API, ts-rs rendering, Svelte 5 syntax, vitest tests written but never run).
- **Next (phase 2, on the human's signal):** `UPDATE_BINDINGS=1 cargo test -p veloce-proto bindings` (confirms the hand-written bindings), `cargo test` per touched crate (veloce-memory, veloce-core, apps/veloce), full pass, vitest + svelte-check; real scenarios (cron `* * * * *`, kill mid-run → interrupted, catch_up, purge effectiveness). Open points for athena: watcher not started under `--stdio`; no `Notice` carries cron jobs (interfaces re-ask `cron.list`); `conversation` field semantics — the proto doc comment says "the bot chooses with the human through the cron tool" but the code auto-creates a dedicated conversation when absent (documented as implemented); `set_cron_job_enabled` keeps `Result<CronJob, ConfigError>`; catch_up keeps a past next run only when the schedule is unchanged; subagent whitelist without `cron`; `cron.run` without a test; docs/llm/veloce.md summary table not updated (out of the docs scope given).

## 2026-12-23 — Cronjobs branch, phase 2: audit and fixes
- **Done:** audit of the branch (core, storage and server, interface and docs), then fixes. Schedule: exactly 5 fields (seconds and year refused) and an occurrence to come, else refused at `cron.add` and left out at the sync. Name: not empty, no `/`, no control character; prompt: not empty. Conversation: only one of the job's bot (id or title), checked at `add`, at the sync and at each run; else the job keeps or creates its dedicated `cron: <name>`. Purge: a declared conversation is never purged; in a dedicated one, only the messages beyond the last 200 that a summary covers. Sync: an invalid table is left out alone (logged) and its old job disabled, the other jobs synced. `cron.enable`: runs nothing, next run from now; refused for a job whose table left the file. A due job that cannot run waits for its next occurrence. Deleting a bot deletes its jobs; deleting a conversation frees its job and removes its tickets. Cron ticket: its answer is not given again to the next turn, `result` = last text of the bot. `task.restart` of a cron ticket runs the job found by its last ticket, refused if the job is gone or disabled. `bot.update` keeps the `[[cron]]` tables of the file; `bot.create` refuses a non-empty `cron`. Docs: PROTOCOL.md (`cron.*`, **Cron jobs**, `CronJob`, cron tickets, upgrade note), veloce-config.md, veloce-tools.md (`--stdio`), veloce-team skill.
- Also: `@` shortcuts (`@hourly`) refused; task.restart without the last ticket needs the same bot, conversation and whole prompt, never a prefix; `task.stop` of a cron ticket cuts the turn in a dedicated conversation only; a skip job cannot be launched twice at once (lock); a table that no longer names a conversation sends the job back to a dedicated one; a malformed `[[cron]]` table is left out alone at load (warning) instead of failing every bot; `prune_tasks` never deletes a running ticket; `prune_messages` reaches the keys `chat#N/<bot>` and old traces; a wipe keeps the jobs without their runs; Settings > Cron jobs reloads at opening and every 30 s, shows a load error, a11y and mobile fixes; Overview labels cron tickets; e2e `cron.spec.ts` (4 tests).
- **Verified (athena, ops/full-tests.sh, TMPDIR=/var/tmp/veloce-athena):** svelte-check 0/0, vitest OK, UI build OK, fmt --check, clippy --workspace --all-targets -D warnings, cargo test --workspace 879 passed 0 failed 2 ignored (incl. `parallel`, `tests/cron.rs` 27, `config_tolerant` 5); e2e 142 passed, 2 failed: `background.spec.ts:93` and `overview.spec.ts:113`, which fail the same on the base `cd5a89f` (before any cron work): pre-existing, out of scope.
- **Not done / not verified:** tickets pruned per conversation, not per job (needs a `job` column); a panic aborts the release server (`panic = "abort"`); the M2 race not tested multi-threaded; no real run on the human's server; downgrade: a bot file with `[[cron]]` is refused by 0.12.0 and `ops/relaunch.sh` does not back up `~/.veloce/bots/`.

## 2026-12-23 — Models of Claude Code listed by the program
- **Done:** `provider.models` of `claude-code` asks the installed program (`initialize` control request, no model called) instead of a constant that missed Opus 5.6 and Sonnet 5.6; the constant is only a fallback. One program at a time is started to list models (`claude`, `vibe-acp`), the list is cached.
- **Verified (athena):** clippy, two unit tests (fake program), and the real `claude` 2.1.357: 14 models.
- **Not verified (at the time of the commit):** full test pass.

## 2026-12-23 — Reliability, block 5: proof of the restore, and tickets that ask or answer after their turn
- **Proof:** a copy of the real database (18 conversations, 19 066 messages, 21 059 usage rows) exported and imported in an empty home, compared table by table. Identical: conversations, messages, summaries, traces, notes, memories, skill versions, usage (same cost). Lost before this change: background tickets, cron job state, read/unread marks, documents of `docs/`, files sent by the human (45). Now all restored; packs carry none of them. An export over the 500 MB that `import` accepts is refused when written, not on the day it is needed. Sent files: 200 MB at most, the latest first.
- **Still not in a backup, on purpose:** goals, keys, token, devices, push, undo points, kept processes, `send_file` files; the copies in `conv-<id>/` that tools read.
- **Fixed, found by the two e2e tests called "pre-existing" until now (they came from the durable tickets, not from an old defect):** a permission asked by a ticket after its turn was shown to nobody and refused after 10 minutes; a finished ticket stayed shown at work until the next message; nothing told that an answer had come. Now the pulse carries the request, the ticket leaves `calls` at once, and the conversation turns unread (no push). A stopped ticket no longer leaves its request behind.
- **Real scenario:** `apps/ui/e2e/durable.spec.ts` on a real server: a ticket outlives its turn, another turn stops one, a restart interrupts one and replays nothing, a room stops at its ceiling, a backup restored elsewhere has the same tickets.
- **Limits:** what a bot does after the turn that called it is not in its exchange, only its answer. `plan.spec.ts` no longer writes its screenshots in the project folder.

## 2026-12-23 — Default context window: 400,000 tokens
- **Done:** a bot without `context_window` is assumed to have 400,000 tokens, between turns (was 64,000) and during a turn (was 128,000); compaction and lightening start at 70 %, 280,000. Fixed whatever the model, by the human's choice: a bot on a smaller model must set its own.

## 2026-12-23 — 0.13.0: version
- Version 0.13.0: durable tickets, cron jobs, spending ceiling per room, complete backup and restore, models listed by the providers, context window of 400,000 tokens by default. `docs/RELIABILITY-IN-PROGRESS.md` removed: the branch is complete.
- **Not done:** not merged, pushed or released yet; full pass to run on this commit.

## 2026-12-23 — Cron page, and a tab bar for five tabs
- **Done:** a "Cron" tab (`apps/ui/src/routes/cron/`) replaces the group at the bottom of the Settings: state, schedule, next and last run, conversation, past runs of every job; add, run, stop, pause, change, remove. A run started elsewhere shows at once (the pulses carry its ticket). New RPC `cron.update`: the name, `enabled` and the history stay.
- **Fixed:** the schedule of a disabled job changed in its file kept the old next run once the job was enabled again.
- **Phones:** only the current tab shows its name, and the tint slides under it. "Vue d'ensemble" becomes "Activité" in French.
- **Limit:** a ticket does not name its job, so in a shared conversation the page only knows the last run.

## 2026-12-23 — Cron jobs: a new dated conversation at each run
- **Done:** `title` in a `[[cron]]` table (`"Audit ({date})"`), in the `cron` tool, in `cron.add` / `cron.update` and in the form of the page: each run opens a new conversation with this title. New nullable column `cronjobs.title`.
- **Limit:** the page shows the run of the last conversation only; each earlier run is in its own conversation.

## 2026-12-23 — Subscription limits, and Settings by category
- **Done:** a pixel gauge of the limits of Claude Code (5 hours, week) and OpenCode Go (5 hours, week, month), in the sidebar on a computer and in the page header on a phone, with the resets on a click. New RPC `quotas.get` and notification `quotas`, sent at the end of each turn. Shown only if a bot uses one of these providers; without a reading it says "unavailable", never 0 %.
- **Sources:** Claude Code from the `rate_limit_event` of its own stream (no probe, no credentials read); OpenCode Go from its documented usage address, only for the built-in declaration.
- **Done:** `/settings` is a list of seven categories, each with its page; the MCP links open the right one.
- **Not verified:** no reading with a real Claude or OpenCode Go account yet. The windows of `rate_limit_event` are not a documented format.
- **Limits:** the quota of Mistral Vibe stays in AI providers, outside the gauge. The built-in OpenCode Go address for messages (`/zen/go/v1`) differs from the one now documented (`/inference/go`): left unchanged.

## 2026-12-23 — 0.13.1: version
- Version 0.13.1: the two changes above.

## 2026-12-24 — Audit: bot files and the gauge
- **Fixed:** a bot file is replaced at once: read while it was being saved, it failed the load of every bot. A window of the gauge that has reset leaves a page left open.
- **Changed:** a bot file that does not read leaves out this bot alone (it stopped them all). New RPC `bot.broken`, shown on the Bots page; also in the log of the server and in `veloce doctor`. Such a bot is not taken for a deleted one: its name stays taken, its cron jobs stay enabled, and a global bot does not stand in for a broken one of the project.

## 2026-12-24 — Cron page: a job that failed says so
- **Done:** an occurrence that did not start (server not running, damaged bot file, previous run still going) is kept on the job, new nullable columns `missed_run` and `missed_why`, and shown on its card until a run starts. A last run that failed or was interrupted is shown there too, no longer only in the folded past runs.
- **Limit:** no push notification. A `[[cron]]` table left out because it is invalid is only in the log of the server.

## 2026-12-24 — A permission request is a toast, no longer a window
- **Changed:** a waiting request never opens the window by itself. A toast stays under the island (bot, action, time left, "+n"): the eye opens the window, the cross puts the toast away without answering, until a new request or a reload. Allow and Deny are only in the window, with the same protections. Closed without an answer, it is a toast again. After a lost connection, only the request that was being read brings its window back.
- **Changed:** the amber pill of the other pages shows only once the toast was put away. The keys of a conversation open the request of this conversation.
- **Fixed:** `--island-extra` never had any effect (`--island-clear` was computed on `:root`), so the pill covered the top of the pages. The content now starts below the toast or the pill, and a thread read midway does not move.
- **Limit:** put away while in another conversation, a request is only seen in the sidebar (computer) or on the list (phone). Without an answer it is still refused after 10 minutes.

## 2026-12-24 — New conversation: a missing folder is created
- **Done:** the folder typed for a new conversation is created with its parents when the conversation starts, never while typing or with "Open". Refused: a relative path, `..`, the private folder of Veloce, a file in the way. The path field says so.
- **Unchanged:** reopening, undo and `set_folder` still refuse a missing folder.

## 2026-12-24 — Goal mode, version 2
- **Fixed:** a bot that waits for another one no longer loses its goal: no turn starts while an `ask` or a `subagent` works in the background, and the first answer starts the next one. An answer is kept if the turn it started fails at once. A new model or folder does not end the wait.
- **Done:** a reviewer (`judge_model`, else `light_model`, else `model`) says at the end of each turn whether the goal is reached, what is missing, or that the bot waits for the human (paused, reason `waiting`). It reads each `goal_done` and `plan_done` report, and refuses two in a turn at most. When it fails, the goal goes on as before.
- **Changed:** `goal.resume` also starts a stopped or a reported goal again, with 20 more turns or 60 more minutes if they were used up; never past the spending cap. A message no longer starts a reported goal again. A new goal takes the place of a reported one.
- **Limit:** a goal does not remember which plan it came from: resumed after another plan was approved, it goes on with that one. A model changed during a turn of a goal still leaves it running without a turn. An answer that comes while an update installs may start a turn that the restart cuts. An older Veloce does not read a goal paused for the reason `waiting`: it shows none.

## 2026-12-24 — A tool call written as text
- **Fixed:** with `claude-code` and `mistral-vibe`, which get the history as text, a model sometimes wrote its elements itself: a call that ran nothing, once even a made-up result. The text is now cut at the first one, unless it is quoted as code, and neither shown, kept nor sent back. A trailing `<br>` goes too.
- **Done:** when nothing else was called, the model is told that nothing ran and goes on in the same turn, twice at most; then a warning says so.
- **Limit:** old messages stay as they are in the database and on screen; only what the model reads is cleaned. Within a run of `claude` that made a real call in the same message, the program still remembers what it wrote.

## 2026-12-24 — Files with a goal
- **Fixed:** files attached to a `/goal` message stayed in the message field and never reached the bot. They now leave with the objective (`goal.start` takes `attachments`), and the start window lists them, takes more (button or paste) and waits for the uploads.

## 2026-12-24 — 0.14.0: version
- Version 0.14.0: goal mode v2 and resume, Mistral Vibe in the subscription gauge, nested `ask` answers, visible cron failures, permission toasts, missing folder creation, robust bot files, tool-call imitation cutting, built-in skill corrections, and files attached to goals.

## 2026-12-25 — Audit: goals, lost messages, Vibe
- **Fixed:** what a bot spends in the background counts in the cap of the goal, even after the turn that started it. Plan mode pauses a goal that runs (reason `plan`): its loop went on and the plan could not be approved. A Stop at the very end of a turn stops the goal.
- **Fixed:** a message whose turn failed before any answer is read by the next turn, in a conversation as in a room, even with another model.
- **Fixed:** the plan mode note was missing from a turn that starts with an answer from the background. `mistral-vibe` got an empty line instead of the one of a goal, and a program that died while it was set up stopped the server. A deleted conversation no longer asks anything.
- **Limit:** a message left this way is in memory only: a restart of the server before the next turn loses it for the bot, and a page reloaded meanwhile does not show it. Three failures that may come from the message itself drop it. An older Veloce does not read a goal paused for the reason `plan`.

## 2026-12-25 — 0.14.1: version
- Version 0.14.1, fixes only: spending cap, plan mode and Stop of a goal, messages of a failed turn kept, Mistral Vibe, plan mode note, deleted conversations, answers cut by mistake.

## 2026-12-25 — A new design, and every changed file
- **Changed:** the web interface has a new look: flat surfaces, thin lines, one set of line icons, new colors in both themes (amber is only for permission requests). Pixel art is left to the companions of the bots. The steps of a turn fold under "N actions", one status strip replaces the stacked bars, and a phone has a fixed tab bar.
- **Done:** a side view in a conversation (code, artifacts, plan, sources, calls). Search and date groups in Conversations, a bot editor in four tabs, schedules in plain words, a chart of the daily spending.
- **Changed:** a permission request is no longer allowed in one click from Activity: "Review" opens the whole request.
- **Done:** the Code tab shows every file changed in the working folder, whatever the tool: the folder is compared before and after each `shell` command and each MCP tool that may write (event `files_changed`, see `PROTOCOL.md`). Reference copies are in `snapshots`, 300 MB at most per folder, removed at the next start.
- **Fixed:** a sub-agent has the look of its bot; work in the background stays in sight.
- **Limit:** changes made at the same time by someone else may be given to a command. `undo` still covers `write` and `edit` only. An older Veloce does not show the exchanges between bots that hold a `files_changed`.

## 2026-12-25 — 0.14.2: version
- Version 0.14.2: new design of the web interface, side view, and every changed file in the Code tab.

## 2026-12-26 — Night audit, answers kept, incomplete searches
- **Fixed (audit):** a page nested without end no longer stops the server; `grep` and `glob` no longer hold it, and end with their turn; the requests of a bot and of its tickets can each be answered; the tickets of a deleted conversation stop with it; `bot_configure` no longer drops a `[[cron]]` table it cannot read; settings and chat display.
- **Done:** the answer of a ticket is written in the database (`tasks.answer`, a new column) until the turn that reads it is stored: a restart of the server no longer loses it.
- **Done:** `grep` and `glob` say when they stopped before the end.
- **Limit:** a ticket still at work when the server stops is interrupted as before, and the bot is not told. A backup made by `veloce export` does not hold the answers not read yet; `job(ticket)` still gives them. `grep` does not say that it skips files over 2 MB or that are not text.

## 2026-12-26 — 0.14.3: version
- Version 0.14.3: fixes of the night audit, answers of background bots kept across a restart, incomplete searches said to the bot, Activity in plain words.

## 2026-12-26 — 0.14.4: mobile navigation and prompt
- Version 0.14.4: floating icon-only mobile navigation capsule; unified floating prompt surface on desktop and mobile, without a horizontal separator or a plan-mode badge.

## 2026-12-27 — Voice calls
- **Done:** a call in a conversation: the microphone is cut into speeches in the browser, transcribed and answered out loud, sentence by sentence. Local engines (Whisper, Pocket TTS in French and English) installed on request only, or an OpenAI-compatible service. A voice per bot, hold to talk, microphone settings per device, one call at a time over all devices.
- **Fixed:** once the connection was back, a call read again replies already said. A reply that came meanwhile is said only if the human had just asked for it out loud.
- **Limit:** the microphone needs HTTPS or localhost. Pocket TTS runs on Linux x86-64 only.

## 2026-12-27 — Night audit
- **Fixed:** `undo` (whole files, the original of a file left alone, a turn that wrote again); a retired bot leaves its rooms and cron jobs; two windows editing a bot or the settings; a deleted bot brought back by a save; an MCP server that never lists its tools; `shell` waiting for what a command left running; the index of a forgotten memory.

## 2026-12-27 — Opening and restart
- **Fixed:** the query of the conversation list cost the square of the length of a turn, under the lock every request waits for, and also at startup. On a copy of a real database: 1.6 s to under 10 ms for the query, about 14 s to 0.3 s for the list on screen, 4 s to 0.1 s for a restart.
- **Changed:** the page comes from the cache of the service worker, and reloads once when a new version takes over. Scripts and style sheets are sent in brotli. `update.check` with `quiet` answers at once.
- **Done:** `GET /.well-known/assetlinks.json` serves the file of that name in the Veloce directory, for an Android application. None is published.

## 2026-12-27 — 0.15.0: version
- Version 0.15.0: voice calls, faster opening and restart, fixes of the night audit.

## 2026-12-27 — Several conversations with one bot
- **Done:** `ask` takes a `thread`: each name is one more conversation with the bot called, with its own memory, at work beside the others, without limit of number. Shown as "bot · thread" under the calls of the bot that asked. The ticket registry keeps it in `target` (`bot~thread`), so the database does not change.
- **Fixed:** a new ask to a bot whose ticket from an earlier turn still ran started without its memory, and nothing said so. It now waits for that ticket.

## 2026-12-28 — First-run assistant in the app
- **Changed:** `/setup` is a new assistant (choice of the AI, connection, first bot, first conversation), without a terminal: API key checked before it is stored, Claude and Mistral subscriptions signed in from the page (`signin.*`, `provider.check_key`, `provider.local`). On a desktop, `install.sh --service` opens the browser the first time.
- **Decided:** `claude auth login` is run unmodified; the code the human pastes goes through Veloce and is not kept. `[web] claude_sign_in = false` turns it off. Before a public release, Anthropic must be asked in writing.

## 2026-12-30 — Reflection after real work
- **Changed:** a bot takes stock of a turn of 15 steps or more, or where a tool failed twice then worked, besides every `reflect_every` messages. Not if the turn already recorded a skill or a memory. No limit per day (decision of the human); `reflect_every = 0` turns it all off.
- **Changed:** the model sees how each call ended, not what it returned (the bot may still quote some of it, under its own name), and has three steps: it must read a skill before it rewrites it, and writes one at most. Prompt chosen from two dry runs on 20 past turns.
- **Fixed:** a reflection no longer takes the place of the kept Vibe session of the conversation.
- **Limits:** it still runs before the end of the turn (about 10 s in the dry runs, 25 at worst). Never in a room, as before. Steps before a question to the human (`ask_user`, `present_plan`) are not counted.
- **Not verified:** the loop with the real `claude` and `vibe-acp` programs.

## 2026-12-30 — Automatic recall of memories
- **Done:** each message of the human in a main conversation searches the saved memories by keywords (FTS5, no embedding, no extra model call): 5 at most, 600 bytes, without the pinned ones already shown. The note is given as data, not as instructions, and is never archived. Not for scheduled jobs.
- **Limits:** replayed on 36 real messages, 32 got memories and about 5 of them were really useful: vague messages bring noise. No relevance threshold yet.

## 2026-12-30 — 0.16.0: version
- Version 0.16.0: first-run assistant, automatic recall, reflection after real work, several conversations with one bot, fixes of the night audits.
- **Decided (human):** the Claude sign-in from the app stays on by default in this version. The human signs in on the page of Anthropic, then pastes the code in Veloce, which hands it to the unmodified `claude auth login` and does not keep it.

## 2026-12-31 — Fixes of the night audit
- **Fixed:** two bots editing the same file at the same time both keep their change; a very long turn can still write after 50 newer ones; a `write` stopped before it starts no longer hides the file from the list of changes; a blank model or provider given to `bot_create` or `bot_configure` is ignored.
- **Fixed:** a scheduled run that the human stops is shown as failed, not done; nothing is started while an update is put in place, so a `catch_up` job is not lost.
- **Fixed:** after a message is sent, the thread goes to the bottom and stays there while the prompt shrinks. Not reproduced on screen, no test of its own.

## 2026-12-31 — Shorter full test pass
- **Changed:** end-to-end tests run on 4 workers, without the film of the page in the traces, and wait on a signal instead of `sleep` in the two tests of the calls bar. With `E2E_NO_BUILD=1`, they use what `E2E_TARGET` already holds. `bun run e2e` alone still builds everything.
- **Decided (human):** published versions keep `lto = "fat"` and one codegen unit; only local builds are light, through environment variables.

## 2026-12-31 — 0.16.1: version
- Version 0.16.1: TinyASR for voice calls, fixes of the night audit, shorter test pass.

## 2027-01-01 — An open conversation follows the list of bots
- **Fixed:** the first conversation of a new installation opens while its bot is alone, so without `ask`, and never got it once other bots were made, until the server restarted. The tools are now compared at each message, in rooms too: a bot added, removed or described otherwise is known at the next one.

## 2026-12-31 — Copilot mode
- **Done:** `/copilot` or the + menu, per conversation, by the human only. Each message then comes with an instruction (`crates/veloce-core/src/copilot.md`): do what was asked, one piece at a time, and ask rather than choose. The bots consulted and the subagents get it too. It turns plan mode off and pauses a running goal; turning plan mode on turns it off.
- **Limits:** an instruction, not a lock: tools and permissions are unchanged.
- **Database:** new column `copilot` of `conversations`, added at startup.

## 2027-01-01 — Fixes of the night audit
- **Fixed:** an MCP server that no longer lists its tools is stopped and marked as failed, unless it works for another bot; each message used to wait for the whole delay again.
- **Fixed:** in a voice call, the answer is no longer read in pieces of words while a bot called on waits for the human; Reconnect reconnects at once.
- **Fixed:** a skill description with Windows line ends is read, and a line break no longer joins two words.
- **Tests:** the revocation of a device no longer fails at random.

## 2027-01-01 — 0.16.2: version
- Version 0.16.2: copilot mode, `ask` in a conversation opened before the other bots, fixes of the night audit.
