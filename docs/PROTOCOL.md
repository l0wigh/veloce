# `veloce serve` protocol

JSON-RPC 2.0, one object per message.

- **WebSocket**: `veloce serve` (`127.0.0.1:7878`, `--listen` to change it), on `/ws` (any other path that asks for an upgrade is accepted too). A connection is authenticated either by the cookie of a paired device, or by a first message `{"jsonrpc":"2.0","id":0,"method":"auth","params":{"token":"…"}}` with the content of `~/.veloce/serve.token`. With a valid cookie, no `auth` message is sent.
- **stdio**: `veloce serve --stdio`, one line per message, no token.

No encryption: from a remote machine, go through a TLS proxy (`[web] public_url`).

The TypeScript types are generated from `crates/veloce-proto` into `apps/ui/src/lib/proto/`, which must not be edited by hand: `cargo test -p veloce-proto` fails when a file there differs from the Rust, and `UPDATE_BINDINGS=1 cargo test -p veloce-proto bindings` rewrites them.

## HTTP

The same port serves the web interface.

| Route | Effect |
|---|---|
| `GET /…` | files of the interface; unknown paths give `index.html` (`404` under `assets/` and `api/`) |
| `GET /health` | `200 {"veloce": version}`, without authentication |
| `GET /api/mcp/oauth/callback?code=…&state=…` | where the provider of an MCP server sends the human's browser back after signing in. No cookie or token (another site navigates here): the `state`, random, in memory, good once for ten minutes and for one server, is the only proof. `200` an HTML page (signed in, or refused by the human), `400` unknown, expired, used `state` or changed configuration, `502` the provider refused the exchange; `Cache-Control: no-store`. The page holds a fixed text and the name of the server, nothing of the request. Other methods give `405`. The checks of `Host` apply |
| `GET /api/session` | `200 {"device": Device}` with a valid cookie, else `401` |
| `POST /api/pair` | body `{"secret": "<secret or code>", "name"?: "…"}`, `Content-Type: application/json`. `200 {"device": Device}` and sets the cookie; `403` invalid, used or expired; `429` too many wrong codes |
| `POST /api/attachments?name=<percent-encoded>` | body: the file itself, at most 100 MiB. Device cookie and allowed `Origin` required (no token). `200 Attachment` `{id, name, media_type, size}`; `401`, `403`, `408`, `413` |
| `GET /api/attachments/<id>?name=<percent-encoded>` | device cookie. `name` (optional) is the file name of the answer, cleaned as at upload, in `filename*`. Images (`inline`) with their type, anything else as `application/octet-stream` and `attachment`; `404` if gone |

Every request and every upgrade is checked against the allowed hosts: `127.0.0.1:<port>`, `localhost:<port>`, `[::1]:<port>` and the host of `public_url`. A `Host` or `Origin` outside this list gives `403`. A WebSocket upgrade or a `POST` without `Origin` is not trusted as a browser: an upgrade needs the token (the cookie is ignored), `POST /api/pair` is refused. A `GET` needs no `Origin` (browsers send none on same-origin reads). Being on the loopback interface grants nothing.

The cookie is `veloce_device`: `HttpOnly; SameSite=Strict; Path=/; Max-Age` (400 days, renewed by `/api/session`), plus `Secure` when `public_url` is `https`. A device unused for 90 days expires. The secret of a pairing link is in the fragment (`<base>/pair#c=<secret>`), so that it reaches no log.

A code is 8 characters shown as `XXXX-XXXX`, case and dash ignored. Five wrong codes block pairing by code for 15 minutes; the link and its QR code, too long to be guessed, keep working. Revoking a device cancels the pending pairings.

## Methods

Errors: `-32601` unknown method (also a method of this document that this version does not implement yet), `-32000` any other failure, with a message for a person.

| Method | Parameters | Result |
|---|---|---|
| `server.hello` | | `ServerInfo` `{version, protocol, capabilities, default_folder}`; `capabilities` are the implemented method names |
| `usage.summary` | `since?` (`"30d"` by default; h, d, w), `bot?`, `room?`, `conversation?`, `caller?`, `by?` (`bot`, `model`, `provider`, `room`, `conv`, `caller`, `day`; bot and model by default) | `{since, groups, total}`, as `veloce usage --json` |
| `spending.get` | none | `{turn_usd, day_usd, rooms_usd, max_steps, today_usd, date, timezone, uncovered, error}` |
| `spending.set` | `turn_usd`, `day_usd`: an amount of 0 or more or `null`; `rooms_usd`: `null` or an object of room → amount; `max_steps`: 1 to 1000; all four required | as `spending.get` |
| `fs.list` | `path?` (default folder) | `FsListing` `{path, parent, entries: [{name, path}]}`: folders only, sorted, inside the home folder; hidden folders and the Veloce directory left out; `parent` is `null` at the home folder |
| `fs.complete` | `conversation`, `query` | `[Completion]`, `Completion` `{path, dir}`, 50 at most: paths under the folder of the conversation (the default folder without one), relative, with `/`; a folder ends with `/`. A `query` with a `/` lists the folder before the last `/` for names starting with the rest (`src/ma`); without one, it searches names by prefix, then substring, then letters in order, down 8 levels (20 000 entries or 200 ms at most); empty, it lists the root. Never given: hidden entries, secret files, the Veloce directory, what leaves the root through `..` or a link. Left out unless the typed path goes into them: `target/`, `node_modules/`, `dist/` and what the `.gitignore` of the root lists (names and `*`/`?` only). A missing path and a refused one both give `[]`. Same right as `fs.list` (announced by `server.hello`) |
| `skill.list` | `bot`, `conversation?` (adds the skills of its project folder) | `[SkillInfo]`, `SkillInfo` `{name, description, builtin}`: the built-in skills, then, for a bot with the `skills` tool, the others. A message starting with `/name`, `name` being one of them, is sent to the model with one more line (in English) asking it to load that skill; what the human sees is unchanged |
| `bot.list` | | bot names |
| `bot.get` | `bot` | `BotDetails` `{spec, persona_text?, project}` |
| `bot.create` | `spec`, `persona_text?` | `BotDetails`; refused if the name exists |
| `bot.update` | `spec`, `persona_text?` | `BotDetails`; replaces the definition of `spec.name`; an absent `persona_text` leaves the persona file |
| `bot.delete` | `bot`, `data` (bool) | changes to the rooms; `data` also erases conversations and memories |
| `provider.list` | | `[ProviderInfo]` `{name, kind, builtin, base_url, key_env, has_key}`; never a key |
| `providers.status` | | `[ProviderStatus]` `{name, kind, state, program?, installed?, version?, key_env?, installing, detail?, bots}`, one per provider of the config (the trial one excepted); `state` is `connected`, `not_connected` (not signed in, or key missing), `program_missing` (`claude` not found) or `broken` (`detail` says why); `program`, `installed`, `version` only for `claude-code` and `mistral-vibe` (`program_missing`: `claude` or `vibe-acp` not found); `allowance?` `{used_percent, resets, pay_as_you_go}` only for a connected `mistral-vibe`, once read (see below); never a key, an account or an e-mail address. Same checks as `veloce doctor` |
| `providers.install` | `provider` (a provider of type `claude-code` or `mistral-vibe`; nothing else is read) | `{started: true}` at once, then `providers.install` notifications. Runs the official installer of Anthropic (`claude`) or of Mistral (`vibe` and `vibe-acp`, through `uv`): fixed address, HTTPS, `~/.local/bin`, no `sudo`; does nothing if the programs are found. Open to any authenticated client; no bot tool reaches it. One at a time: a second call fails with "already running" |
| `provider.models` | `provider` | model names |
| `provider.set_key` | `provider`, `key` | `null`; written to the `env` file, usable at once |
| `provider.add` | `name`, `kind` (`openai`, `anthropic`, `gemini`), `base_url` (may be absent except for `openai`), `key_env?` (default `<NAME>_API_KEY`; `""` for an endpoint without key; must end in `_API_KEY` and belong to no other provider) | `ProviderInfo` |
| `provider.remove` | `provider` | `null`; custom providers only |
| `conversation.list` | | `[Conversation]` `{id, bot, folder, title, updated_at?, preview?, reasoning?, provider?, model?, state?, unread?}`, most recent first. `unread` (absent when false) is true when a turn of the bot ended (`message_end` or `error`, not a turn the human stopped) after the last `conversation.read`; it is kept in the database and is the same for every device. The conversations that existed before this field are read |
| `conversation.create` | `bot`, `folder?`, `provider?` + `model?` (as for `set_model`) | `Conversation` |
| `conversation.open` | `conversation` | `{conversation, summary, history, traces, notes, running}` (`traces`: what the consulted bots did for the `ask` and sub-agent calls of `history`, one per call; `notes`: `[{message, event}]`, the `message_end` (usage and cost line) and `learned` events of finished turns, `message` being the index in `history` of the last message of the turn, to show again without celebration; `running`: `[{call_id, started_ms}]`, when the calls to other bots seen in the replayed events began; `questions`: `[{call_id, questions}]`, every series of `ask_user` of `history`, as the server understood it, oldest first), then the events arrive, those of the running turn replayed first (see below) |
| `conversation.read` | `conversation` | `Conversation`. The human read it, on this device or another: it is no longer `unread`. If it was, every connection receives `conversation_updated`. Call it when the conversation is shown, and again when it comes back to the front. Refused if the conversation does not exist |
| `conversation.rename` | `conversation`, `title` | `Conversation` |
| `conversation.set_folder` | `conversation`, `folder` (or `null`: default folder) | `Conversation`; clients receive `closed` and the current turn is abandoned |
| `conversation.set_reasoning` | `conversation`, `reasoning` (`Effort` or `null`: the bot's) | `Conversation` |
| `conversation.set_plan` | `conversation`, `plan` (boolean) | `Conversation` (`plan` present when true). Plan mode: the bot can read and search, the server refuses any change; lent to the bots it calls on and to its subagents; applies from the next step of a turn under way; turning it on again erases a plan under way |
| `plan.approve` | `conversation`, `version` | `Conversation`. The human approves the plan proposed by the bot (`Conversation.plan_state`, phase `proposed`): refused if `version` is not the current one, if the plan is not `proposed`, or while a turn runs. Phase becomes `approved`, plan mode is turned off, and `Plan approved: carry it out (<path>).` is sent as a message of the human. Everything the bot does then follows its usual rights |
| `plan.finish` | `conversation` | `Conversation`. The human closes the plan the bot reported on: refused unless the phase is `reported`. The state is erased, nothing is sent to the bot; the file stays |
| `conversation.set_model` | `conversation`, `provider?`, `model?` (both, or neither: the bot's) | `Conversation`; as `set_folder`, clients receive `closed` and the current turn is abandoned |
| `conversation.delete` | `conversation` | `null`; erases permanently |
| `goal.start` | `conversation`, `objective`, `max_turns` (1 to 200, default 20), `cap_usd` (optional, above 0), `max_minutes` (optional, 5 to 1440), `plan_version` (optional) | `Conversation`. Gives the bot a goal (see **Goal**) and sends `objective` as the message of the human. With `plan_version`, the plan proposed in that version is approved and the goal starts in one operation (nothing is left half done if either fails); `plan_done` then reports on both, `goal_done` is not offered, and `plan.finish` confirms both. Refused: empty or over-long objective (4 000 characters), limits out of range, plan mode or a plan proposed, a turn running, a goal running, paused or reported |
| `goal.stop` | `conversation` | `Conversation`. Stops a running or paused goal (`stopped`, reason `stop`); a turn under way is cancelled |
| `goal.resume` | `conversation` | `Conversation`. Resumes a paused goal: a turn starts at once. Refused unless the phase is `paused` and nothing runs |
| `goal.close` | `conversation` | `Conversation`. The human confirms the goal the bot reported (`done`); nothing is sent to the bot. Refused unless the phase is `reported` |
| `activity.subscribe` | | `[Activity]` `{conversation, state, awaiting_answer, goal}` of the conversations open on the server, then `activity` notifications |
| `overview.subscribe` | | `[Pulse]` of the conversations open on the server, then `pulse` notifications. See **Overview** |
| `message.send` | `conversation`, `text`, `reasoning?` (this turn only), `attachments?` (at most 20 ids) | `null`; accepted during a turn, see below |
| `turn.cancel` | `conversation` | `null` |
| `turn.undo` | `conversation` | `Undone` `{restored, skipped}`: reverts `write`/`edit` of the last turn of this conversation that wrote (files changed since are skipped); refused while a turn runs in its folder |
| `task.list` | `conversation`, `state?` (`running`, `done`, `stopped`, `interrupted`) | `[TaskInfo]`, the durable tickets of the conversation, the oldest first (see *Durable tickets*) |
| `task.stop` | `conversation`, `id` | the `TaskInfo`, `stopped`: the delegated turn is really cut (for a ticket of kind `cron`, see below); refused if the ticket is unknown, of another conversation, or not running |
| `task.restart` | `conversation`, `id` | a **new** `TaskInfo` (`running`), which replays the input kept in the registry, run server side — never any text from the interface; refused as `task.stop`. A ticket of kind `cron` runs its job again, as `cron.run`: the job is found by its last ticket, and the restart is refused if the job no longer exists or is disabled |
| `permission.answer` | `conversation`, `call_id`, `allow`, `always?` (boolean, default false) | `false` if the request is no longer waiting. `always: true` with `allow: true`, for the request of a tool of an MCP server only, first adds an `allow` rule for exactly that tool to the user's `policy.toml` (`tool = "mcp__<server>__<tool>"`, `pattern = "*"`; nothing if the same rule is there), then answers. The tool is the one the server announced for this `call_id`, never one the caller names. Refused (the request stays pending) if the request is not waiting, if the tool is not `mcp__<server>__<tool>` (the Claude Code bridge `mcp__veloce__…` included), or if the file cannot be written. The rule applies from the next turn. `always` is ignored when `allow` is false |
| `question.answer` | `conversation`, `id` (the `call_id` of the `ask_user` call), `replies` (`Reply[]`, one per question, in order), `reasoning` (optional, as `message.send`) | `null`. Answers a series of questions of the bot (see **Questions**): sent as a message of the human holding `{"type":"replies"}`, by the same path and with the same rules as `message.send`. Refused with the reason if `id` is unknown, if the series is no longer waiting (already answered, or a message of the human came after it), if a turn is running, or if a reply does not fit its question |
| `update.status` | | `UpdateStatus` `{state, current, offered, error, how}` |
| `update.check` | `quiet?` | `UpdateStatus`, after asking the release source now. With `quiet: true` (the interface loading), the source is asked at most once every 10 minutes (else the known status is returned) and a `failed` status is kept; without it, the limit is ignored and a failure is forgotten |
| `update.install` | `when`: `"now"` or `"idle"` | `{status, busy}`, see below; refused when `how` is `manual` |
| `update.cancel` | | `UpdateStatus`; only a `waiting` installation is cancelled |
| `process.list` | | `[ProcessInfo]` `{number, command, project, bot, conversation?, started, ended?, state, code?}`, `state` being `running`, `exited` or `stopped` |
| `process.output` | `process` (number) | the last lines of its log, one string |
| `mcp.list` | | `{servers: [McpServer]}`, one per `[mcp.<name>]` of `config.toml`, see **MCP servers** |
| `mcp.get` | `name` | the editable part of one server: `{name, scope, transport, config, secrets, revision}` |
| `mcp.save` | `name`, `config`, `secrets?`, `revision?` | the server as `mcp.get` gives it. `config` has the keys of `[mcp.<name>]`. `revision` absent creates (refused if the name exists), present replaces and is refused if the declaration changed since it was read. `secrets`, `{VARIABLE: value}`, writes values to the `env` file; a variable the declaration does not name is refused. Stops the running server |
| `mcp.test` | `name?` or `config`, `secrets?` | `{ok, server, tools, tokens, collisions, error}`: starts the server in a manager of its own (20 s at most) and lists its tools; with `config`, a draft not saved, `name` being optional. Values of `secrets` are used for this test only |
| `mcp.delete` | `name` | `{bots, revocation, message?}`: removes the table and the server from the bots that name it (`bots` lists them), revoking an OAuth sign-in (`revocation`: `done`, `unsupported`, `failed` with `message`, or `none`) |
| `mcp.enable` | `server`, `bot`, `on` (boolean) | `{bot, mcp}`: the servers of the bot after the change |
| `mcp.oauth.start` | `name` | `{authorize_url, redirect_uri, paste}`; see **MCP servers**. Refused for a server that does not use `auth = "oauth"`, or when the server has no address (`--stdio` without `public_url`) |
| `mcp.oauth.logout` | `name` | `{revocation, message?}` as `mcp.delete`; forgets the tokens |
| `mcp.oauth.paste` | `name`, `url` | `{oauth}` (state of the sign-in). `url` is the address the browser was sent back to (`…/api/mcp/oauth/callback?code=…&state=…`), 4096 characters at most |
| `process.stop` | `process` | `null`, once it has ended |
| `process.restart` | `process` | `null`; runs the recorded command again, refused if it runs or 5 already do in its project |
| `process.clear` | `process` | `null`; forgets an ended one and its log |
| `pairing.create` | | `Pairing` `{url, code, qr_svg, expires_at}`; single use, 5 minutes |
| `device.list` | | `[Device]` `{id, name, created_at, last_seen_at, current}` |
| `device.rename` | `id`, `name` | `Device` |
| `device.revoke` | `id` | `false` if there was no such device; its connections are closed |
| `cron.list` | `bot?` | `[CronJob]`, every job, or only those of the bot |
| `cron.add` | `bot`, `name`, `schedule`, `prompt`, `conversation?` (id or title), `enabled?` (default true), `catch_up?` (default false), `on_overlap?` (`"skip"` or `"allow"`, default `"skip"`) | `CronJob`; the name, the prompt and the schedule are validated, an id already taken is refused, `conversation` must be one of the bot; the `[[cron]]` table is written into the bot file (see **Cron jobs**) |
| `cron.remove` | `id` (`<bot>/<name>`) | `null`; the `[[cron]]` table leaves the bot file, the tickets are kept |
| `cron.enable` | `id`, `enabled` | `CronJob`; enabling runs nothing: the job gets a next run from now. A job whose table is gone from the bot file cannot be enabled |
| `cron.run` | `id` | `TaskInfo`: the job runs now, as the watcher does (see **Cron jobs**) |

`bot.create` and `bot.update` refuse a `parent` that differs from the stored one (absent keeps it), and `can_create_bots` for a bot that has one. With `persona_text`, the file is `personas/<name>.md`, whatever `spec.persona` says; the text of the current persona sent back unchanged writes nothing. `spec.role` is trimmed and dropped when empty; one line of 40 characters at most, else refused. `spec.tools` is always the list of the tools the bot has, by name: the `all` and `-name` of the bot files never appear in the protocol, and are refused there. `spec.cron` is read-only: `bot.update` keeps the `[[cron]]` tables of the file whatever it is sent, and `bot.create` refuses any. Cron jobs change through `cron.*` only.

Deletions ask for no confirmation: that is up to the interface.

A conversation's `provider` and `model` override the bot's. The provider must be configured, have its key and list the model (`provider.models`). With another provider than the bot's, its `light_model`, `judge_model` and `context_window` are ignored: the defaults apply. Bots it consults or creates keep their own configuration.

**Questions.** The bot of a conversation (not the bots it consults, not its subagents; with or without plan mode) has an `ask_user` tool: a series of 1 to 5 questions for the human. Not a mode: nothing turns it on. Each question has `title` (300 characters at most), `header` (12 at most), `context` (Markdown, 4 000 at most), `kind` (`single`, `multi`, `confirm`, `text`, `number`), `options` (2 to 8, only for `single` and `multi`: `label`, unique in the question, `description`, `preview`), `recommended` (an option label, or `yes`/`no` for `confirm`: highlighted, never selected), `other` (a free answer too, on by default for `single` and `multi`), `min`/`max` (number of choices for `multi`, bounds for `number`), `unit`, `long`, `default`, `placeholder`, `optional`. The server checks the call and refuses a malformed one to the model with the reason; what is useless for a kind is ignored. When it succeeds the turn **ends** at once (as `present_plan`; a second `ask_user` in the turn, or one after `present_plan` or `plan_done`, is refused) and a `questions` event `{call_id, questions}` is sent. The series is identified by the `call_id` of the call. Its state is read from the history, nothing else is kept (so the export holds it): **waiting** when it is the last successful `ask_user` and no message of the human came after it; **answered** when the next message of the human holds a `replies` part with its `call_id`; **without answer** when that message does not (the human wrote instead). `Conversation.awaiting_answer` (absent when false) is true while a series waits, in `conversation.list` and `conversation.open`.

`Reply`, one per question: `{"type":"choices","selected":[labels],"other":text?}` (`single`, `multi`; a non-empty `other` counts for one choice), `{"type":"text","text"}`, `{"type":"number","value"}`, `{"type":"confirm","yes"}`, `{"type":"skipped"}` (only for an `optional` question), `{"type":"delegated"}` ("decide for me", allowed on any question). The server checks them against the questions (type, labels, number of choices, bounds, required answer); an interface checks the same, the server decides. In the history the message of the human is a part `{"type":"replies","call_id","replies","text"}`; `text` is what the model reads (the title of each question, then the reply; `(skipped)` or `(the user lets you decide: take the recommended choice if any)`), the same for every provider, and the judge reads it as a message of the human. The windows receive it as a `user_message` carrying that text, the `call_id` and the `replies` (absent from any other message): an interface draws the replies, not the text. Push notification: "asks you a question" (title: the bot), in place of the end-of-turn one.

**Goal.** A goal is a loop the server runs for the bot of a conversation (not the bots it consults, not its subagents): after each turn it starts another by itself, until the bot reports or a stop is reached. `Conversation.goal_state` is `{objective, phase, reason, turn, max_turns, cap_microusd, spent_microusd, priced_calls, unpriced_calls, cost_partial, max_minutes, started_ms, elapsed_ms, report, errors, idle_turns}`. `phase`: `running`; `paused` (nothing runs until `goal.resume`; `reason` `subscription`, the quota of a subscription such as `claude-code` is reached, no new try; or `restart`, the server restarted: a running goal is paused when `veloce serve` starts); `reported` (the bot called `goal_done(report)`, offered only while the goal runs: it ends the turn and the loop, `report` holds the text; `goal.close` confirms, a message of the human starts the loop again, with a turn more if it was the last); `stopped` (`reason`: `turns`, `time`, `cap`, `errors` (3 in a row), `no_progress` (2 turns in a row without a tool call), `stop`); `done`. A new goal replaces a `stopped` or `done` one. `turn` counts the turns begun while the goal ran, including those of the human's messages and answers; `elapsed_ms` is working time only. `spent_microusd` adds every priced model call of the bot, the bots it consults, its copies and the judge; calls without a price (a subscription) are in `unpriced_calls` and not in the total, `cost_partial` meaning some calls had a price and others had not. The cap is checked before each model call, in every branch, and the turn stops at once; the duration is checked at each turn and cuts the turn under way; the daily and per-turn limits go on applying. An `ask_user` series or a permission request pauses the loop without changing the phase: the next turn starts after the answer. A message of the human during the goal is read at the next turn, and the Stop of the turn stops the goal. Each turn the server starts is announced by a `nudged` event `{nudge}` and kept in the history as a part `{"type":"goal_nudge", turn, max_turns, spent_microusd, cap_microusd, elapsed_minutes, max_minutes, text}` of a `user` message: `text` is what the model reads, written by the server; it is never the human's. Each change of the state is sent as a `goal` event `{goal: GoalState | null}`, and `Activity.goal` (absent without a goal) carries the phase; a conversation whose goal runs is `running` between two turns. The state is not in the export: an imported conversation has no goal. Push notifications: one when the bot reports ("Goal reached: confirm the end"), one when the goal stops on its own (with the reason; never for Stop), one when it pauses for the subscription; the end of each turn says nothing meanwhile.

**MCP servers.** `[mcp.<name>]` of the global `config.toml` (see `veloce-mcp.md`); the methods read and write that file and the bot files, and give the values of secrets to the `env` file without ever returning them. An entry of `mcp.list`: `{name, scope: "global", transport: "stdio"|"http", config, secrets, revision, state, tools, tokens, error, oauth, auth: "none"|"bearer"|"oauth", target, bots}`. `config` is the declaration (keys of the TOML table, `McpServer`); `secrets` is `[{name, set}]`, one per variable it names; `revision` identifies the declaration for `mcp.save`; `state` is `idle`, `starting`, `ready`, `failed`, `not_connected` or `reconnect` (OAuth: signed out, or sign-in to renew), and `deleted` in a `mcp.state` notification for a server that is gone; `tools` (a count) and `tokens` (their weight, an estimate) are known when `ready`, `error` when `failed`; `oauth` is `null`, or `{connected: true, expires_at, scopes}`, or `{connected: false, reconnect}`; `target` is the command or the address; `bots` is `[{name, project}]`, the bots that name the server. `mcp.test` tools are `{name, original, read_only, description}` (`name` as the model sees it, `original` as the server named it, the description cut to 200 characters); `collisions` lists the tools set aside because their name was taken. OAuth: `mcp.oauth.start` gives `authorize_url` (open it in a browser), `redirect_uri` (`<public_url>/api/mcp/oauth/callback`, or `http://localhost:<port>/…` without `public_url`) and `paste` (true when only this machine can be reached: the browser may fail to load the return page, and the human then sends its address with `mcp.oauth.paste`). One sign-in per server is pending at a time (16 in all), lost at a restart. `mcp.oauth.paste` makes the same checks as the route. Which bots may use a server is `BotSpec.mcp`, also changed by `mcp.enable`. A bot made or changed by `bot_create` / `bot_configure` gets at most the servers of its creator.

**Plan.** In plan mode (`conversation.set_plan`) the bot gets a `present_plan(title, plan)` tool (the bot of the conversation only: not the bots it consults, not its subagents; one call per turn, 20 000 characters at most). The server writes `<project folder>/.veloce/plans/<YYYY-MM-DD>-<slug>.md` (a new version rewrites the same file; no link is ever followed, a refused path gives an error to the bot), and the turn **ends** at once: the model is not called again, and nothing restarts the bot but a message of the human. `Conversation.plan_state` is then `{path, version, phase}`, `phase` being `proposed` (shown, waiting for `plan.approve`), `approved` (carried out), or `reported` (the bot called `plan_done(report)`, offered only while a plan is `approved` or `reported`; it closes nothing and ends the turn; a message of the human sets the phase back to `approved`; `plan.finish` closes it). Each change is also sent as a `plan` event, whoever made it. While the phase is `approved` or `reported`, each message to the bot comes with a line giving the path (never the content), not kept in the history. Turning plan mode on again erases the plan. The plan is in the export (`plans`), the file is not. The call and the text of the plan or report are in the `present_plan` and `plan_done` calls of the history. Push notifications: "Plan ready for review" on `proposed`, "Plan report ready" on `reported`, in place of the end-of-turn one.

`Effort` is `off`, `low`, `medium`, `high` or `max`. The level of a turn is the message's, else the conversation's, else the bot's (`reasoning` in its file), else the model's own default. A provider that cannot apply it says so once with a `warning`.

A message sent during a turn is read by that turn after its current tool step, stored as a `text` part of the `tool` message holding the results. Its `reasoning` then does not apply. Messages the turn did not read, cancelled turn included, make a single next turn: joined by a blank line, with the `reasoning` of the last one. In both cases an `absorbed` event (`id`, `count`) tells that `count` messages will not have a turn of their own; for merged messages it comes before the `message_start` of turn `id`. Rooms and consulted bots are not affected.

**Cron jobs.** A bot file declares `[[cron]]` tables (see `veloce-config.md`); at each occurrence of its schedule the job asks the bot its `prompt` in its conversation. A schedule has exactly 5 fields (no seconds, no year, no `@hourly`), in the server's time zone, and must occur again. A name is not empty, without `/` or control character; a prompt is not empty. The tables are synced into the database at every server start: a job removed from the file is disabled, its history kept; an invalid table is left out alone (logged) and the job it declared is disabled, the other jobs are synced. A watcher runs the due jobs every 30 seconds, under `veloce serve` only (`listen()`, not `--stdio`). Each run is a **durable ticket** of kind `cron`: visible in `task.list`, written `interrupted` at a restart and never replayed; its `caller` and `target` are the bot itself. The conversation is one of the bot's, named by the table (id or title); else a dedicated one titled `cron: <name>`, created at the first run and reused after. A job never writes in a conversation of another bot. Deleting the conversation frees the job, which creates a dedicated one at its next run; the tickets of the conversation go with it. Deleting a bot deletes its jobs. `on_overlap` is `skip` by default: an occurrence whose previous run is still running is skipped and only the next run moves; `allow` starts a run anyway. `catch_up` is false by default: an occurrence missed while the server was down is not replayed and the next run is computed from now; `true` runs the missed occurrence once, as soon as the watcher ticks after the startup. A due job that cannot run (its bot deleted, its conversation refused, its previous run still going under `skip`) is logged and waits for its next occurrence; it is not tried again at every tick. At startup, the jobs of a bot that no longer exists are disabled, history kept. Storage is bounded: at each run the cron tickets of the conversation beyond the last 50 are purged and, in a dedicated conversation only, its `ask` and `subagent` tickets beyond the last 50 and its messages beyond the last 200 that a summary already covers: what the model still reads is never cut, and a declared conversation keeps its history. A permission request of a cron run, with no human present to answer, is refused at its expiry (600 s) like any unanswered request; the refusal is in the conversation, and the ticket holds what the bot wrote last. For a ticket of kind `cron`, `task.stop` writes the ticket `stopped` and, in a dedicated conversation, cuts the turn as the Stop of the interface does; in a declared conversation the turn may be the human's, so it is not cut. No notification carries the cron jobs: an interface learns of a run by asking `cron.list` again. `cron.add`, `cron.remove` and `cron.enable` write the bot file as well as the database, so a change survives the next startup.

`CronJob` = `{id, bot, name, schedule, prompt, conversation?, dedicated, enabled, catch_up, on_overlap, last_run?, next_run?, last_ticket?}`: `id` is `<bot>/<name>`; `conversation` is the id of the resolved conversation, null before the first run; `dedicated` tells that it was created for the job; `last_run` and `next_run` are Unix times in **seconds** (unlike `TaskInfo`); `last_ticket` is the ticket of the last run.

*Upgrade note.* A bot file with `[[cron]]` tables is refused by a version older than this one, and with it the whole configuration: before going back to such a version, remove the tables from `bots/*.toml` (or restore `bots/` from a backup).

## Web Push

| Method | Params | Result |
|---|---|---|
| `push.status` | `endpoint?` (this browser's subscription), `lang` | `{available, key, subscribed}` of the calling device only; `key` is the VAPID public key |
| `push.subscribe` | `endpoint`, `p256dh`, `auth`, `lang` | `null`; replaces the subscription of the calling device |
| `push.unsubscribe` | none | `null` |
| `push.seen` | `ask` | `null`; answer to `presence_asked` |

Without a paired device (token, `--stdio`), `available` is `false` and the two changes are refused. No method returns an address, the private key or another device's state.

`endpoint` must be `https`, without credentials, at most 2048 bytes, and lead to a public address: numbers are checked when given, names by the resolver of the connection itself. No proxy, no redirection, 10 s, the body of the answer is not read. A 404 or 410 removes the subscription; so does the revocation of its device (checked again before each send).

A push is sent when a permission is asked (consulted bots and subagents included), and when a turn ends (`message_end`) or fails (`error`); none for `cancelled`. First, each connection receives `{"method":"presence_asked","params":{"conversation","ask"}}`: a page that is visible, shows that conversation and was used less than 2 minutes ago (pointer, keyboard, wheel, touch, return to the front, loading) calls `push.seen` within 2 s, and then nothing is sent. The encrypted message (RFC 8291) is `{"title": bot, "body": fixed text in the device's language, "conversation": id}`: the title of a conversation comes from its first message and is not sent. Headers: `Topic` `conversation-<id>`, `TTL` 600 (permission) or 86400, `Urgency` `high` or `normal`.

Key and subscriptions are in `push.json` (mode 600) in the Veloce directory, in no export or backup; `veloce clean` and `uninstall --purge` remove it.

The worker of the notifications is `/push-sw.js`, registered with the scope `/push/`: it controls no page, handles no request and caches nothing.

## Attachments

`id` is the SHA-256 of the content. `media_type` is told by the first bytes: `image/png`, `image/jpeg`, `image/gif`, `image/webp`, else `application/octet-stream`. The name is reduced to its last component, without control characters, 180 bytes at most; the same content sent again takes the latest name.

Files live in `$XDG_CACHE_HOME/veloce/attachments/` (else `~/.cache/veloce/attachments/`), which may be deleted at any time: `[attachment missing: name]` then replaces them for the model and in `history` (the first characters of the id if the name is gone with it).

`user_message` carries the files of the message in `attachments` (`Attachment[]`, absent when there is none; a file already gone is left out).

`conversation.delete`, `bot.delete` with its data and the same commands of the CLI remove `conv-<conversation>/`; the uploads themselves stay, as other conversations may share them, until `veloce clean` empties the cache (only the names above, never through a link).

In a message, an image is a part `{"type": "image", "media_type", "id", "name"}`, never its content. Only the images of the latest 3 user turns are sent to the model, older ones as `[image: name]`; summaries, reflection and the judge only see that text. Another file is copied to `conv-<conversation>/` there, under a name a shell takes unquoted, and becomes a `text` part `Attached file: <path> (<size> bytes)` after the typed text, followed by a part `{"type": "file", "id", "name", "media_type", "size"}` with its original name. The latter is for interfaces only: no model is sent it. Histories written before it only hold the line. In `history`, once the upload is gone, the part is removed and its line becomes `[attachment missing: <original name>]`. An interface treats a `file` part as standing for the line just before it. The tools of that conversation read this folder without asking; `deny` and `ask` rules and the refusal of secret files still apply.

Without `folder`, the bot works in the default folder (`default_folder` of the global config, else `~/veloce-work`).

In `usage.summary`, `since` in the result is a Unix time in seconds. `total` and each group have `calls`, `input`, `output`, `cache_read`, `cache_write`, `cost_usd` (`null` if no call has a price), `unpriced_calls` and `partial`; each group also has a field per grouping key (`null` outside any room, conversation or delegation).

`spending.*` are the spending limits, kept in `spending.json` in the Veloce directory. `null` is no limit, 0 allows no billed call. `rooms_usd` maps a room to its ceiling in dollars (`null`: no ceiling per room), kept in the file as `room_microusd` (millionths of a dollar). It is checked before each billed model call of a turn in that room — a room turn and the bots it lends to (`ask`, subagent): once the room has spent that much in total (every call with a price, all time), the call is refused with a message naming the room, like the other limits. `today_usd` adds up the calls with a price since midnight in the server's time zone (`date`, `timezone` such as `UTC+01:00`). `uncovered` names the bots no limit applies to (`claude-code`). `error` tells that the file cannot be read: billed calls are then refused until `spending.set` rewrites it. A turn stopped by a limit ends with an `error` event.

`max_steps` is the number of tool steps a turn may take (200 by default, also when the file cannot be read or does not say), for every bot, `claude-code` included. It is read when a turn starts; the bots consulted and the subagents have the same number, each counting its own steps. A turn stopped by it ends with an `error` event too, and its work stays in the history.

## Notifications

`{"method":"event","params":{"conversation":1,"type":…}}`, with the `Event` types of `crates/veloce-proto/src/lib.rs`: `user_message`, `message_start`, `delta`, `reasoning_delta` (the model's reasoning, not kept), `tool_call_requested`, `judged` (the judge's verdict under the `smart` profile: `call_id`, `allowed`, `reason`), `permission_asked` (`expires_at` in Unix seconds), `tool_result`, `delegated` (what a consulted bot is doing, in `event`; `call_id` names the `ask` call it serves), `ask_sent`, `ask_answered`, `absorbed`, `learned`, `plan` (`{plan: PlanState | null}`: the plan of the conversation changed, see below), `goal` (`{goal: GoalState | null}`, see **Goal**), `nudged` (`{nudge}`: the server starts a turn of the goal, see **Goal**), `questions` (`{call_id, questions}`: the bot asked a series, see **Questions**), `compacted`, `warning`, then `message_end`, `cancelled` or `error` at the end of a turn.

Several calls of one step may run at once. Their `tool_call_requested` are all sent first, in the order of the calls; each `tool_result` follows when its call ends, in any order, so match them by `call_id` (the history keeps the order of the calls). Events of consulted bots may interleave. Only one permission request waits at a time in a conversation, consulted bots included: the next `permission_asked` is sent once the previous one is answered, and its `expires_at` counts from then.

### Opening during a turn

The `history` of `conversation.open` lacks the turns that have not ended. Its answer is followed by the events of the running turn since it started, as `event` notifications, then by the live ones: applied in this order to the history, they give what an interface open from the start shows, without gap nor repetition. They include the `user_message` of the turn and of the messages still waiting. An interface opening again a conversation it holds drops what it showed, and any event of this conversation received before the answer: the server sends nothing of the new subscription before it.

The replay differs from what was sent live: consecutive `delta` or `reasoning_delta` of one bot are joined; an answered `permission_asked` is left out (a waiting one keeps its `expires_at`). Past about 1 MiB, the oldest detail is lost: text from its beginning, a finished call with everything about it. A running call, its permission request and the messages of the user are always there.

### Background asks

An `ask` with `"wait": false` in its arguments does not wait for the bot. On a server that keeps the registry of durable tickets (`veloce serve`), an `ask` or a `subagent` with `wait: false` is durable instead: see *Durable tickets* below. What follows holds for `shell` with `wait: false`, and for asks and subagents when no registry is kept (the CLI). Once allowed, it sends, in this order:

1. `ask_sent`: `{"id", "call_id", "ticket", "bot"}`. `ticket` numbers the background asks of the turn from 1; on a server that keeps the registry, every background ticket draws from one global numbering instead (see *Durable tickets*), so a durable ticket and a command of the same turn never share a number.
2. `tool_result` of `call_id`: only the text giving the ticket to the model.
3. `delegated` events of `call_id`, at any time until the bot is done, also while the asking bot writes, runs tools or waits.
4. `ask_answered`: `{"id", "call_id", "ticket", "bot", "content", "is_error"}`, when the answer enters the history of turn `id`: between two steps, or just before `cancelled` or `error` for an answer the model never read.

A turn does not reach `message_end` with an ask of its own unanswered: after a reply without any call, it waits for an answer or a message of the user (`absorbed`), then calls the model again, and `delta` goes on under the same `id`. When the turn is stopped, fails or passes, the bots still at work that belong to it are stopped: each gets an `ask_answered` with `is_error` true and the content `stopped before answering`, before the event that ends the turn, so that no ticket stays without an answer. A durable ticket is neither waited for nor stopped (see *Durable tickets*). A turn of which nothing is kept (a `pass` without a word) sends none, and a consulted bot dropped with its turn neither: an interface takes the asks of an ended turn without an answer as interrupted. A consulted bot has its own background asks, their events inside its `delegated`.

`shell` with `wait: false` goes the same way, with the same tickets, `ask_sent` and `ask_answered` then carrying `command`, the command line, and an empty `bot`; it has no `delegated`. The permission is asked before `ask_sent`, and its `summary` says that the command runs in the background and for how long. A command still running when the turn ends is killed, its `ask_answered` giving the output it had written.

In the history, an answer is a part `{"type": "answer", "call_id", "ticket", "bot", "content", "is_error"}` (and `command` for a `shell`) of a `tool` message: after the results of the last step (beside the messages of the user), or in a `tool` message of its own after an assistant message without any call. It is never something the user wrote, and does not start a turn. A background ask is known there by `wait: false` in the arguments of its `tool_call` and by its `answer`, which may come several messages later.

`{"method":"closed","params":{"conversation":1}}`: the conversation was closed (deleted, or one of its bots was); reopen it if it still exists.

`{"method":"lagged","params":{"conversation":1}}`: the interface has fallen behind; reopen the conversation.

`{"method":"activity","params":{"conversation":1,"state":"idle"|"running"|"permission","awaiting_answer":false,"goal":"running"}}`: after `activity.subscribe`. `goal` (absent without a goal) is the phase of its goal. `awaiting_answer` (absent when false) is true once the turn that asked a series is over, and false again as soon as a message or replies leave.

**Overview.** `overview.subscribe` answers with one `Pulse` per conversation open on the server, then sends `{"method":"pulse","params":Pulse}` for each change; a `pulse` replaces the one before it for the same `conversation`. It is a summary, not the stream of events. The server keeps it in memory: it covers only open conversations and starts again from nothing at a restart. There is no unsubscribe; the notifications stop with the connection (as `activity`).

`Pulse` = `{conversation, bot, state, awaiting_answer?, turn_started_at?, last_tool?, calls?, tasks?, judged?, permission?, questions?, goal?, plan?}`; the `?` fields are absent when empty or false.
- `state`, `awaiting_answer` and `goal` are those of `activity`; `plan` is the phase of the plan (`proposed`, `approved`, `reported`).
- `turn_started_at`: milliseconds since the epoch at which the conversation stopped being idle; absent when idle.
- `last_tool`: `{call_id, name, summary, status}` of the last tool of the bot; `summary` is the arguments as one line of JSON, cut at 200 characters (`…` ends a cut one); `status` is `running`, `ok` or `error`. It stays after the turn; a tool still running when the turn ends becomes `error`.
- `calls`: the bots it consulted (`ask`) that are not done: `{bot, call_id?, ticket?, background?, started_at, last_tool?}`. `ticket` and `background` are set once the ask goes on in the background. At the end of a turn the calls in the foreground are dropped, those in the background stay until their answer.
- `tasks`: the durable tickets of the conversation, as `task.list` gives them (see *Durable tickets*).
- `judged`: the last five verdicts of the judge, the oldest first: `{call_id, tool?, allowed, reason, at}`; `tool` is absent if the server did not see the call.
- `permission`: the request that waits for `permission.answer`: `{call_id, summary, reason, expires_at?, bot?, arguments?}` (the last two for a background ticket, see *Durable tickets*).
- `questions`: number of questions of the series that waits for the human (with `awaiting_answer`). It is absent after a restart of the server, while `awaiting_answer` is still true.

A conversation is sent at most twice a second, but for a change of state, of permission, of questions, of goal or of plan, which is sent at once. The last change is never held back for good: it is sent when the delay is over. A client too slow to read loses nothing for good: the server then sends the current `Pulse` of every open conversation, and an idle one (`state` `idle`, no `calls`, no `permission`) for those closed meanwhile.

`{"method":"update","params":UpdateStatus}`: sent to every connection at each change.

`{"method":"mcp.state","params":{"name":"github","state":"ready","tools":3,"tokens":420,"error":null,"oauth":null,"result":"connected"}}`: sent to every connection when a server starts, fails, stops, is saved or removed, or a sign-in ends. Same fields as an entry of `mcp.list` for its state; `result` (absent otherwise) is the outcome of a sign-in: `connected`, `denied`, `failed` or `signed_out`.

`{"method":"device_paired","params":{"device":Device}}` and `{"method":"device_revoked","params":{"id":2}}`: sent to every connection. A revoked device's own connection is closed instead.

`{"method":"conversations_deleted","params":{"conversations":[1]}}`: sent to every connection after `conversation.delete` or `bot.delete` with its data (not after a command of the CLI). Their numbers will be given again: drop what was kept under them (drafts, unsent files).

`{"method":"conversation_updated","params":{"conversation":Conversation}}`: sent to every connection, the one that asked included, when a conversation turns `unread` (a turn of the bot ended) or is read (`conversation.read`, only if it was unread). The `Conversation` is as `conversation.list` gives it now. Not sent for the other changes of a conversation. A client that was away asks `conversation.list` again.

`message_end` may carry `cost_usd`: the US dollars spent by the turn, consulted bots included. It is absent if no call has a known price; `cost_partial: true` (absent otherwise) says that some calls are left out of it.

A permission request with no answer is refused after 10 minutes.

`processes` (`{"processes": [ProcessInfo]}`, the whole list) is sent to every WebSocket connection when a kept process starts or ends; not over `--stdio`, where `process.list` is to be asked again. Kept processes are stopped when the server receives SIGTERM or SIGINT, or its standard input closes with `--stdio`.

`providers.install` (`{"phase":"line"|"done"|"failed","provider":…,"text":…}`) is sent to every WebSocket connection during an installation started by `providers.install`: one `line` per line of the installer (colors removed), then `done` (`text` says where and which version) or `failed` (`text` says why). Notifications can be lost when a connection is slow: `providers.status` has `installing` for the one that is running.

`allowance` of `providers.status` (a connected `mistral-vibe` only): Vibe answers `/usage` itself, without calling the model. The reading starts a `vibe-acp` (a few seconds), so `providers.status` never waits for it: it returns the last reading, and no `allowance` at all the first time (the next call, a few seconds later, has it). At most one reading every 10 minutes per provider; an unreadable answer (not signed in, no Vibe plan) gives no `allowance`. `used_percent` can exceed 100 with pay-as-you-go (`pay_as_you_go`: usage past 100 % is billed); `resets` is the day as Vibe writes it (`22 Jan 2027`) or null.

### Durable tickets

On a server that keeps the registry (`veloce serve`), an `ask` or a `subagent` with `wait: false` is **durable**: recorded in the `tasks` table of the database, run on the server, and outliving the turn that started it. Without a registry (the CLI), it belongs to its turn, as above. `shell` with `wait: false` is never durable: a command still running when the turn ends is killed, as above.

- The calling turn does not wait for a durable ticket and does not stop it: it reaches `message_end` with the ticket still `running`, and no `ask_answered` `stopped before answering` is written for it. While the calling turn runs, what the ticket says reaches the interface as above (`delegated`, and its answer as `ask_answered` between two steps or before the end of the turn).
- When the ticket ends, its outcome is written in the registry (`done`, with `result` and `is_error`). If a turn of the conversation is running, the answer is delivered to it as above; otherwise it is kept, and injected at the start of the next turn of the conversation: one `answer` part per ticket arrived meanwhile, in ticket order, in a `tool` message right after the message of the human, with an `ask_answered` event at the start of the turn.
- `job` reads or stops a durable ticket of the conversation, whichever turn started it: its state, how long it has run, its result cut short; with `stop`, the delegated turn is really cut and the ticket written `stopped`. A ticket of another conversation is refused with a clear message.
- A permission request of a durable ticket reaches the interface as above while the turn that started it runs. Once that turn is over, no event tells it: it is the `permission` of the pulse of the conversation, with `bot` (who asks) and `arguments` (of the call; absent above 100 kB), and `permission.answer` answers it. The state of the conversation stays `idle`, and nothing wakes the human (no push notification). Without an answer it is **refused at its expiry** (10 minutes). Several wait in line: the pulse shows the oldest.
- An answer that comes while no turn runs marks the conversation unread, without a notification; the ticket leaves `Pulse.calls` at once. A ticket stopped on request does neither.
- A ticket of kind `cron` is the exception: its answer is already in the conversation, so it is only written in the registry, never delivered to a turn. Its `result` is the last text the bot wrote in that turn, cut short; a turn that wrote no text ends the ticket with `is_error`.
- When the server restarts, every ticket still `running` is written `interrupted`: never replayed automatically, which would spend twice. Relaunching is explicit, by `task.restart`.

`TaskInfo` = `{id, conversation, caller, target, kind, state, created, ended?, result?, is_error?}`: `created` and `ended` are milliseconds since the epoch, `kind` is `ask`, `subagent` or `cron`, `target` is the bot called (or `bot#n` for a subagent), and `result` with `is_error` are absent while the ticket runs. The numbers are global and never reused; on a server, the background commands of a turn (`shell` with `wait: false`) draw from the same numbering, so no two background tickets ever share a number, whichever turn started them. `Pulse.tasks` carries the `TaskInfo` of the conversation, and a change of ticket republishes the pulse.

### Subagents

`subagent(task, wait?)`, given to a bot by `subagent` in its `tools`, runs a copy of it: no new method or event. A copy is shown like a consulted bot, under the name `<bot>#<n>` (`n` counts the copies of the turn; `#` is in no bot name): in `delegated.bot`, in the `message_start` inside it, and with `wait: false` in `ask_sent`, `ask_answered` and the `answer` part. Its permission requests come inside its `delegated`. 4 run at once per turn; one that waits sends nothing until it starts. Its replies are recorded in `usage` with the purpose `subagent`, `bot` and `caller` being the bot.

## Update

`state` is `idle` (nothing newer known), `available`, `waiting`, `installing`, `restarting` or `failed` (with `error`). The server looks for a version 10 seconds after it starts, then every hour, silently (and never more than once in 10 minutes for the interfaces' quiet checks); never with `--stdio`. `how` is `service` only when the process is the installed user service; else it is `manual`, and the user runs `veloce update`.

With `"now"`, `install` is refused while a conversation is not `idle`: `busy` lists them (`[Activity]`) and nothing is done. With `"idle"`, the version is downloaded and verified, then installed once every conversation is idle; messages are taken meanwhile. The wait is lost if the server restarts. A second `install` while one is under way changes nothing.

While the binary is being replaced, `message.send` and `turn.undo` are refused. A helper outside the service (`systemd-run --user`, a copy of the old binary) puts the new one in place, restarts the service and waits 30 seconds for `GET /health` to give the new version; else it puts the old one back, and the server that starts says `failed`. An interface that reconnects to another `version` loads its page again.

# Publishing an update

Once: `minisign -G`, then in the global config of each machine:

```toml
[update]
url = "https://example.org/releases/latest"
public_key = "RWQ…"
```

For each version, publish the binary and its signature at this address:

```bash
minisign -Sm veloce-linux-x86_64 -t "veloce 0.2.0 linux-x86_64"
```
