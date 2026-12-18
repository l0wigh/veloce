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
| `usage.summary` | `since?` (`"30d"` by default; h, d, w), `bot?`, `room?`, `conversation?`, `by?` (`bot`, `model`, `provider`, `room`, `conv`, `day`; bot and model by default) | `{since, groups, total}`, as `veloce usage --json` |
| `spending.get` | none | `{turn_usd, day_usd, max_steps, today_usd, date, timezone, uncovered, error}` |
| `spending.set` | `turn_usd`, `day_usd`: an amount of 0 or more or `null`; `max_steps`: 1 to 1000; all three required | as `spending.get` |
| `fs.list` | `path?` (default folder) | `FsListing` `{path, parent, entries: [{name, path}]}`: folders only, sorted, inside the home folder; hidden folders and the Veloce directory left out; `parent` is `null` at the home folder |
| `fs.complete` | `conversation`, `query` | `[Completion]`, `Completion` `{path, dir}`, 50 at most: paths under the folder of the conversation (the default folder without one), relative, with `/`; a folder ends with `/`. A `query` with a `/` lists the folder before the last `/` for names starting with the rest (`src/ma`); without one, it searches names by prefix, then substring, then letters in order, down 8 levels (20 000 entries or 200 ms at most); empty, it lists the root. Never given: hidden entries, secret files, the Veloce directory, what leaves the root through `..` or a link. Left out unless the typed path goes into them: `target/`, `node_modules/`, `dist/` and what the `.gitignore` of the root lists (names and `*`/`?` only). A missing path and a refused one both give `[]`. Same right as `fs.list` (announced by `server.hello`) |
| `skill.list` | `bot`, `conversation?` (adds the skills of its project folder) | `[SkillInfo]`, `SkillInfo` `{name, description, builtin}`: the built-in skills, then, for a bot with the `skills` tool, the others. A message starting with `/name`, `name` being one of them, is sent to the model with one more line (in English) asking it to load that skill; what the human sees is unchanged |
| `bot.list` | | bot names |
| `bot.get` | `bot` | `BotDetails` `{spec, persona_text?, project}` |
| `bot.create` | `spec`, `persona_text?` | `BotDetails`; refused if the name exists |
| `bot.update` | `spec`, `persona_text?` | `BotDetails`; replaces the definition of `spec.name`; an absent `persona_text` leaves the persona file |
| `bot.delete` | `bot`, `data` (bool) | changes to the rooms; `data` also erases conversations and memories |
| `provider.list` | | `[ProviderInfo]` `{name, kind, builtin, base_url, key_env, has_key}`; never a key |
| `provider.models` | `provider` | model names |
| `provider.set_key` | `provider`, `key` | `null`; written to the `env` file, usable at once |
| `provider.add` | `name`, `kind` (`openai`, `anthropic`, `gemini`), `base_url` (may be absent except for `openai`), `key_env?` (default `<NAME>_API_KEY`; `""` for an endpoint without key; must end in `_API_KEY` and belong to no other provider) | `ProviderInfo` |
| `provider.remove` | `provider` | `null`; custom providers only |
| `conversation.list` | | `[Conversation]` `{id, bot, folder, title, updated_at?, preview?, reasoning?, provider?, model?, state?}`, most recent first |
| `conversation.create` | `bot`, `folder?`, `provider?` + `model?` (as for `set_model`) | `Conversation` |
| `conversation.open` | `conversation` | `{conversation, summary, history, traces, notes, running}` (`traces`: what the consulted bots did for the `ask` and sub-agent calls of `history`, one per call; `notes`: `[{message, event}]`, the `message_end` (usage and cost line) and `learned` events of finished turns, `message` being the index in `history` of the last message of the turn, to show again without celebration; `running`: `[{call_id, started_ms}]`, when the calls to other bots seen in the replayed events began), then the events arrive, those of the running turn replayed first (see below) |
| `conversation.rename` | `conversation`, `title` | `Conversation` |
| `conversation.set_folder` | `conversation`, `folder` (or `null`: default folder) | `Conversation`; clients receive `closed` and the current turn is abandoned |
| `conversation.set_reasoning` | `conversation`, `reasoning` (`Effort` or `null`: the bot's) | `Conversation` |
| `conversation.set_plan` | `conversation`, `plan` (boolean) | `Conversation` (`plan` present when true). Plan mode: the bot can read and search, the server refuses any change; lent to the bots it calls on and to its subagents; applies from the next step of a turn under way; turning it on again erases a plan under way |
| `plan.approve` | `conversation`, `version` | `Conversation`. The human approves the plan proposed by the bot (`Conversation.plan_state`, phase `proposed`): refused if `version` is not the current one, if the plan is not `proposed`, or while a turn runs. Phase becomes `approved`, plan mode is turned off, and `Plan approved: carry it out (<path>).` is sent as a message of the human. Everything the bot does then follows its usual rights |
| `plan.finish` | `conversation` | `Conversation`. The human closes the plan the bot reported on: refused unless the phase is `reported`. The state is erased, nothing is sent to the bot; the file stays |
| `conversation.set_model` | `conversation`, `provider?`, `model?` (both, or neither: the bot's) | `Conversation`; as `set_folder`, clients receive `closed` and the current turn is abandoned |
| `conversation.delete` | `conversation` | `null`; erases permanently |
| `activity.subscribe` | | `[Activity]` `{conversation, state}` of the conversations open on the server, then `activity` notifications |
| `message.send` | `conversation`, `text`, `reasoning?` (this turn only), `attachments?` (at most 20 ids) | `null`; accepted during a turn, see below |
| `turn.cancel` | `conversation` | `null` |
| `turn.undo` | `conversation` | `Undone` `{restored, skipped}`: reverts `write`/`edit` of the last turn of this conversation that wrote (files changed since are skipped); refused while a turn runs in its folder |
| `permission.answer` | `conversation`, `call_id`, `allow` | `false` if the request is no longer waiting |
| `update.status` | | `UpdateStatus` `{state, current, offered, error, how}` |
| `update.check` | `quiet?` | `UpdateStatus`, after asking the release source now. With `quiet: true` (the interface loading), the source is asked at most once every 10 minutes (else the known status is returned) and a `failed` status is kept; without it, the limit is ignored and a failure is forgotten |
| `update.install` | `when`: `"now"` or `"idle"` | `{status, busy}`, see below; refused when `how` is `manual` |
| `update.cancel` | | `UpdateStatus`; only a `waiting` installation is cancelled |
| `process.list` | | `[ProcessInfo]` `{number, command, project, bot, conversation?, started, ended?, state, code?}`, `state` being `running`, `exited` or `stopped` |
| `process.output` | `process` (number) | the last lines of its log, one string |
| `process.stop` | `process` | `null`, once it has ended |
| `process.restart` | `process` | `null`; runs the recorded command again, refused if it runs or 5 already do in its project |
| `process.clear` | `process` | `null`; forgets an ended one and its log |
| `pairing.create` | | `Pairing` `{url, code, qr_svg, expires_at}`; single use, 5 minutes |
| `device.list` | | `[Device]` `{id, name, created_at, last_seen_at, current}` |
| `device.rename` | `id`, `name` | `Device` |
| `device.revoke` | `id` | `false` if there was no such device; its connections are closed |

`bot.create` and `bot.update` refuse a `parent` that differs from the stored one (absent keeps it), and `can_create_bots` for a bot that has one. With `persona_text`, the file is `personas/<name>.md`, whatever `spec.persona` says; the text of the current persona sent back unchanged writes nothing. `spec.tools` is always the list of the tools the bot has, by name: the `all` and `-name` of the bot files never appear in the protocol, and are refused there.

Deletions ask for no confirmation: that is up to the interface.

A conversation's `provider` and `model` override the bot's. The provider must be configured, have its key and list the model (`provider.models`). With another provider than the bot's, its `light_model`, `judge_model` and `context_window` are ignored: the defaults apply. Bots it consults or creates keep their own configuration.

**Plan.** In plan mode (`conversation.set_plan`) the bot gets a `present_plan(title, plan)` tool (the bot of the conversation only: not the bots it consults, not its subagents; one call per turn, 20 000 characters at most). The server writes `<project folder>/.veloce/plans/<YYYY-MM-DD>-<slug>.md` (a new version rewrites the same file; no link is ever followed, a refused path gives an error to the bot), and the turn **ends** at once: the model is not called again, and nothing restarts the bot but a message of the human. `Conversation.plan_state` is then `{path, version, phase}`, `phase` being `proposed` (shown, waiting for `plan.approve`), `approved` (carried out), or `reported` (the bot called `plan_done(report)`, offered only while a plan is `approved` or `reported`; it closes nothing and ends the turn; a message of the human sets the phase back to `approved`; `plan.finish` closes it). Each change is also sent as a `plan` event, whoever made it. While the phase is `approved` or `reported`, each message to the bot comes with a line giving the path (never the content), not kept in the history. Turning plan mode on again erases the plan. The plan is in the export (`plans`), the file is not. The call and the text of the plan or report are in the `present_plan` and `plan_done` calls of the history. Push notifications: "Plan ready for review" on `proposed`, "Plan report ready" on `reported`, in place of the end-of-turn one.

`Effort` is `off`, `low`, `medium`, `high` or `max`. The level of a turn is the message's, else the conversation's, else the bot's (`reasoning` in its file), else the model's own default. A provider that cannot apply it says so once with a `warning`.

A message sent during a turn is read by that turn after its current tool step, stored as a `text` part of the `tool` message holding the results. Its `reasoning` then does not apply. Messages the turn did not read, cancelled turn included, make a single next turn: joined by a blank line, with the `reasoning` of the last one. In both cases an `absorbed` event (`id`, `count`) tells that `count` messages will not have a turn of their own; for merged messages it comes before the `message_start` of turn `id`. Rooms and consulted bots are not affected.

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

In `usage.summary`, `since` in the result is a Unix time in seconds. `total` and each group have `calls`, `input`, `output`, `cache_read`, `cache_write`, `cost_usd` (`null` if no call has a price), `unpriced_calls` and `partial`; each group also has a field per grouping key (`null` outside any room or conversation).

`spending.*` are the spending limits, kept in `spending.json` in the Veloce directory. `null` is no limit, 0 allows no billed call. `today_usd` adds up the calls with a price since midnight in the server's time zone (`date`, `timezone` such as `UTC+01:00`). `uncovered` names the bots no limit applies to (`claude-code`). `error` tells that the file cannot be read: billed calls are then refused until `spending.set` rewrites it. A turn stopped by a limit ends with an `error` event.

`max_steps` is the number of tool steps a turn may take (200 by default, also when the file cannot be read or does not say), for every bot, `claude-code` included. It is read when a turn starts; the bots consulted and the subagents have the same number, each counting its own steps. A turn stopped by it ends with an `error` event too, and its work stays in the history.

## Notifications

`{"method":"event","params":{"conversation":1,"type":…}}`, with the `Event` types of `crates/veloce-proto/src/lib.rs`: `user_message`, `message_start`, `delta`, `reasoning_delta` (the model's reasoning, not kept), `tool_call_requested`, `judged` (the judge's verdict under the `smart` profile: `call_id`, `allowed`, `reason`), `permission_asked` (`expires_at` in Unix seconds), `tool_result`, `delegated` (what a consulted bot is doing, in `event`; `call_id` names the `ask` call it serves), `ask_sent`, `ask_answered`, `absorbed`, `learned`, `plan` (`{plan: PlanState | null}`: the plan of the conversation changed, see below), `compacted`, `warning`, then `message_end`, `cancelled` or `error` at the end of a turn.

Several calls of one step may run at once. Their `tool_call_requested` are all sent first, in the order of the calls; each `tool_result` follows when its call ends, in any order, so match them by `call_id` (the history keeps the order of the calls). Events of consulted bots may interleave. Only one permission request waits at a time in a conversation, consulted bots included: the next `permission_asked` is sent once the previous one is answered, and its `expires_at` counts from then.

### Opening during a turn

The `history` of `conversation.open` lacks the turns that have not ended. Its answer is followed by the events of the running turn since it started, as `event` notifications, then by the live ones: applied in this order to the history, they give what an interface open from the start shows, without gap nor repetition. They include the `user_message` of the turn and of the messages still waiting. An interface opening again a conversation it holds drops what it showed, and any event of this conversation received before the answer: the server sends nothing of the new subscription before it.

The replay differs from what was sent live: consecutive `delta` or `reasoning_delta` of one bot are joined; an answered `permission_asked` is left out (a waiting one keeps its `expires_at`). Past about 1 MiB, the oldest detail is lost: text from its beginning, a finished call with everything about it. A running call, its permission request and the messages of the user are always there.

### Background asks

An `ask` with `"wait": false` in its arguments does not wait for the bot. Once allowed, it sends, in this order:

1. `ask_sent`: `{"id", "call_id", "ticket", "bot"}`. `ticket` numbers the background asks of the turn from 1.
2. `tool_result` of `call_id`: only the text giving the ticket to the model.
3. `delegated` events of `call_id`, at any time until the bot is done, also while the asking bot writes, runs tools or waits.
4. `ask_answered`: `{"id", "call_id", "ticket", "bot", "content", "is_error"}`, when the answer enters the history of turn `id`: between two steps, or just before `cancelled` or `error` for an answer the model never read.

A turn does not reach `message_end` with an ask unanswered: after a reply without any call, it waits for an answer or a message of the user (`absorbed`), then calls the model again, and `delta` goes on under the same `id`. When the turn is stopped, fails or passes, the bots still at work are stopped: each gets an `ask_answered` with `is_error` true and the content `stopped before answering`, before the event that ends the turn, so that no ticket stays without an answer. A turn of which nothing is kept (a `pass` without a word) sends none, and a consulted bot dropped with its turn neither: an interface takes the asks of an ended turn without an answer as interrupted. A consulted bot has its own background asks, their events inside its `delegated`.

`shell` with `wait: false` goes the same way, with the same tickets, `ask_sent` and `ask_answered` then carrying `command`, the command line, and an empty `bot`; it has no `delegated`. The permission is asked before `ask_sent`, and its `summary` says that the command runs in the background and for how long. A command still running when the turn ends is killed, its `ask_answered` giving the output it had written.

In the history, an answer is a part `{"type": "answer", "call_id", "ticket", "bot", "content", "is_error"}` (and `command` for a `shell`) of a `tool` message: after the results of the last step (beside the messages of the user), or in a `tool` message of its own after an assistant message without any call. It is never something the user wrote, and does not start a turn. A background ask is known there by `wait: false` in the arguments of its `tool_call` and by its `answer`, which may come several messages later.

`{"method":"closed","params":{"conversation":1}}`: the conversation was closed (deleted, or one of its bots was); reopen it if it still exists.

`{"method":"lagged","params":{"conversation":1}}`: the interface has fallen behind; reopen the conversation.

`{"method":"activity","params":{"conversation":1,"state":"idle"|"running"|"permission"}}`: after `activity.subscribe`.

`{"method":"update","params":UpdateStatus}`: sent to every connection at each change.

`{"method":"device_paired","params":{"device":Device}}` and `{"method":"device_revoked","params":{"id":2}}`: sent to every connection. A revoked device's own connection is closed instead.

`{"method":"conversations_deleted","params":{"conversations":[1]}}`: sent to every connection after `conversation.delete` or `bot.delete` with its data (not after a command of the CLI). Their numbers will be given again: drop what was kept under them (drafts, unsent files).

`message_end` may carry `cost_usd`: the US dollars spent by the turn, consulted bots included. It is absent if no call has a known price; `cost_partial: true` (absent otherwise) says that some calls are left out of it.

A permission request with no answer is refused after 10 minutes.

`processes` (`{"processes": [ProcessInfo]}`, the whole list) is sent to every WebSocket connection when a kept process starts or ends; not over `--stdio`, where `process.list` is to be asked again. Kept processes are stopped when the server receives SIGTERM or SIGINT, or its standard input closes with `--stdio`.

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
