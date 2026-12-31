# Veloce: tools

Part of the Veloce reference (`veloce.md` lists the others).

The tools, as named after `-`, in `--tools` and in the protocol, and what each gives the model:

| In `tools` | Model tools |
|---|---|
| `read`, `write`, `edit`, `glob`, `grep`, `http_fetch`, `web_search` | same names |
| `read` | also `show_image` (shows a PNG, JPEG, GIF or WebP of the folder to the user, 10 MB at most, under the rules of `read`; the copy shown has no metadata (JPEG APP1, PNG eXIf/text chunks, WebP EXIF/XMP removed) and a malformed or cut image is refused; not for subagents or consulted bots), and `show_html` (shows an HTML page, `path` or `content`, one self-contained UTF-8 file of 2 MB at most, no network, in a sandboxed frame; stored in the attachment cache as an artifact and served by `/api/artifacts/<id>` only; the same `name` again is a new version; same restrictions), and `send_file` (sends a file of the folder that the user downloads from the conversation, any type, 100 MB at most, not a folder, copied as is in the attachment cache and served by `/api/attachments/<id>` as a download, never inline except images; not in exports; same restrictions) |
| `shell` | `shell`, and `job` (read or stop a background command or a kept process) |
| `ask` | `ask` (consult another bot), and `job` (see whether a bot asked without waiting still works, or stop it) |
| `subagent` | `subagent` (run copies of the bot, 4 at once per turn) |
| `memory` | `memory_save`, `memory_search`, `memory_forget` |
| `skills` | `skill_write`, and `skill_load` for all skills |

Tools of the MCP servers a bot may use (`mcp = [...]` in its file) join these as
`mcp__<server>__<tool>`, under the same policy: see `veloce-mcp.md`. They are not in `tools`.

Always present: `skill_load` for the built-in `veloce-*` skills, and `doc_read` (lists and
reads the shared documents). Every bot is also offered `cron` (see below), whether its file declares any job or not; like these it is not named in `tools`. When relevant: `recall`
(old messages), `send` and `pass` (rooms), `bot_create`, `bot_configure`, `bot_list`,
`bot_retire` (`can_create_bots = true`; the retired bot leaves its rooms and loses its cron jobs,
and it is refused, with nothing changed, if a room would be left empty). A bot consulted through `ask` gets the intersection of its tools
and the caller's.

Calls a model makes in one message run at the same time where their order cannot matter: `ask`
calls run together and beside the other tools (two to the same conversation of a bot one after
the other, so that it remembers), and reads (`read`, `glob`, `grep`, `recall`) run together. Anything else (write,
shell, network, memory…) waits for the calls before it other than `ask`, and what follows it
waits for it. A write does not wait for a bot asked before it: put it in a later message if it
must. Bots share the folder: two that edit the same files can undo each other's work.

`ask` or `subagent` with `"wait": false` returns a ticket at once: the bot goes on, and the answer
is given to it between two of its steps. Under `veloce serve` the ticket outlives the turn: if the
turn ends first, the bot asked goes on working and the answer is given at the start of the next
turn; nothing starts that turn, except a running goal. The human's Stop ends the turn, not these
tickets: `job(ticket, stop: true)` does, or the human stopping the ticket. A restart of the server
interrupts it: no answer comes, `job(ticket)` says so, and it is not run again by itself. An answer
that came before the restart is still given at the start of the next turn. A
permission it asks for is refused after 10 minutes. Elsewhere
(`chat`, `room`), and for a bot that was itself called by `ask`, the turn ends only once every answer has come, and stopping it (or `pass`, an
error, the step limit) stops the bots still at work. Asks to the same conversation
of a bot follow each other, in the order they were made; under `veloce serve`, a ticket of an
earlier turn that still runs is waited for too, or can be stopped with `job`.

`ask` with a `thread` (1 to 40 letters, digits, `-` or `_`) goes to a named conversation with that
bot. A new name opens one that starts from nothing; the same name again, in this turn or a later
one, goes on with it. Each keeps its own memory and works beside the others, without limit of
number: one bot can so be given several tasks at once. Without `thread`, the ask goes to the usual
conversation. They all show under the calls of the bot that asked, never in the list of
conversations, and they share the folder: give each its own files.

`grep` and `glob` stop at 200 matches, or after 50 000 files and folders. The result then ends with
a line `[incomplete: …]`: "no match" with that line does not mean that there is none. Search again
with a narrower `pattern` or a `path` closer to what is looked for.

### The web: `web_search` and `http_fetch`

`web_search(query, count?)` looks something up and returns numbered titles, URLs and snippets
(10 results by default, 20 at most). It uses Exa (hosted MCP server, no key); the query leaves
for that third party. If Exa fails (network, rate limit, answer not understood), DuckDuckGo's page
without JavaScript is tried once, and the result says so: `(duckduckgo, exa failed: <reason>)`;
if both fail the error gives both reasons. Exa requests are paced for the whole process (4 per
30 s, the next one waits; one retry after an HTTP 429). A captcha or a page that changed is an
error, never an empty list. `[search] provider = "none"` in `config.toml` removes the tool;
`"duckduckgo"` uses only DuckDuckGo, no fallback; `"exa"` is the default. Subagents have it too.

`http_fetch(url, format?, max_chars?, offset?)` reads a page. `format` is `markdown` (default:
the main part of an HTML page, without scripts, menus and footers, as Markdown) or `raw` (the
body as it is). JSON and other text come back as they are. `max_chars` (12000 by default)
and `offset` read a long page by pieces: a cut result ends with
`[truncated: N characters of M shown from X; call again with offset=Y]`. The result begins with
the status, the final URL, the content type and the size, and the content is framed as data from
outside, never as instructions. A binary (PDF, image, archive) is not read: the bot is sent to
`curl -L -o` in the shell. At most 5 MB are read, in 30 s; a page is kept 15 minutes in memory
(32 pages, 20 MB at most), so reading the next pieces costs no new request.

Redirections to the same host are followed (5 at most); to another host, the address is given
back and the bot calls again, which goes through the permission again. Addresses of the machine
and of its network are refused, after the name is resolved and at each redirection, and the
address checked is the one connected to: loopback, private (10/8, 172.16/12, 192.168/16), shared
(100.64/10), link-local (169.254/16, cloud metadata included, fe80::/10), unique local
(fc00::/7), unspecified, multicast, and IPv4 inside IPv6. Use `shell` for `localhost`.

Both tools are a network access for the policy, subject `search: <query>` or the URL. `yolo` and
`auto` allow it; under `smart` the judge looks at each call (a query or URL that carries
data out, a domain unrelated to the task, a request that seems to come from a page just read) and
asks the human if it refuses or hesitates; `strict` asks every time. `deny` and `ask` rules
of `policy.toml` keep priority over the profile (tool `http_fetch` or `web_search`).

`shell` takes `timeout` in seconds (120 by default, 1800 with `"wait": false`), bounded by
`[shell] max_timeout` (7200 by default) and, for a command waited for, by 1800. A command that
reaches it, or that is stopped, gives the output it had written; a long output keeps its start
and its end. With `"wait": false` the permission is asked first, then the bot gets a ticket,
numbered with those of `ask`, and goes on as above. `job(ticket)` shows the last lines and the
time of one of its own commands of the turn, `job(ticket, stop: true)` ends it. On the ticket of an
`ask` without waiting, `job(ticket)` says whether the bot still works and `job(ticket, stop: true)`
cuts its work short: it will not remember this request, the files it already changed stay so, and
its answer is "stopped on request". Without `keep`, no command outlives the turn: its end or a stop kills the whole process group.
A command that is over but left a program holding its output (`server & other`) is not waited for:
after 3 s that program is killed, and the result is the real one of the command, with a line that
says so. `a & b & wait` waits for both.

`shell(command, keep: true)`, without `timeout` or `wait`, starts a process that goes on after
the turn: a server, a watcher. Only under `veloce serve`: `chat` and `room` refuse it. It is a
permission of its own: an `allow` rule of `shell` does not give it (`tool = "keep"` does), a
`deny` or `ask` rule of `shell` still applies, and only `yolo` runs it without asking (under
`smart` the judge may allow it). 5 at most run per project, the project being the folder the
conversation works in (all conversations without a folder share the default one). The bot gets a
number (`p1`) and the first lines; `job(process: "p1")`, with `stop` to end it, works for every
bot of the project that has `shell`, and those running are recalled to it at the start of a turn.
An end of its own is told once to the bot that started it, at its next step or turn; nothing
wakes it. The human sees them under "Running processes" (stop, run again, clear). Each log keeps
its last 1 to 2 MB. They are stopped when the server stops or restarts (updates included), and
when their conversation or bot is deleted from the server.


## Cron jobs (`cron`)

`cron(action, ...)` manages the cron jobs of the bot's own file — the `[[cron]]` tables of `veloce-config.md`. Every bot is offered it, whether its file declares any job yet or not, and it is not named in `tools`. It acts through the hub of a server running the scheduler (`veloce serve`); anywhere else (the CLI) it answers that the scheduler is not running. Under `--stdio` the tool works but nothing runs the jobs on schedule.

- `list`: the jobs of the bot, one per line — name, schedule, enabled or not, next run.
- `add(name, schedule, prompt, conversation?, title?, enabled?, catch_up?, on_overlap?)`: creates a job; the name (not empty, no `/`), the prompt (not empty) and the schedule (exactly 5 fields, occurring again) are validated, an existing name is refused. `conversation` must be one of the bot's; without it, the job gets a dedicated one; with `title` instead, each run opens a new one with this title, `{date}` being the day.
- `remove(name)`: deletes the job; its tickets are kept.
- `enable(name, enabled)`: sets whether it runs; enabling runs nothing, the next run is computed from now.
- `run(name)`: starts the job now and answers its ticket number; refused if the job is disabled.

`add`, `remove` and `enable` write the `[[cron]]` table into the bot file as well as the database, so the change survives the sync of the next startup. At each occurrence of its schedule the job asks the bot its `prompt` in its conversation, as a durable ticket of kind `cron` (see `PROTOCOL.md`). Policy: `list` and `run` are `Talk`, `add`, `remove` and `enable` are `Manage`, and the subject the rules match is the bot's own name.

## `/skill` messages
A message that starts with `/name`, `name` being a skill the bot can load (the built-in
`veloce-*`, and the others if it has `skills`), reaches the model with one more line asking it to
load that skill. The web interface offers them after `/`, and files of the folder after `@`
(this only inserts the path into the text).

## Asking the user (`ask_user`)
`ask_user(questions)` is for the bot of a conversation only (not the bots it consults, not its
subagents), with or without plan mode. Use it when a decision is the user's: an ambiguous choice,
a preference, a risky action. Prefer it to questions written in plain text. Not for "shall I
continue?". It takes 1 to 5 questions, each with a
`title`, a `kind` (`single`, `multi`, `confirm`, `text`, `number`) and, as needed, `options` (2 to 8
for `single` and `multi`, each with a unique `label`, a `description`, a `preview`), `recommended`
(your advice: shown to the user, never chosen for them), `other`, `min`/`max`, `unit`, `optional`.
A malformed call is refused with the reason: correct it and call again.
- The turn ends as soon as the questions are shown. The answers come as the user's next message,
  one per question, under the title of the question. `(skipped)` is a question they left out.
  `(the user lets you decide: take the recommended choice if any)` is "decide for me": do so.
- One series per turn: a second `ask_user`, or one with `present_plan` or `plan_done`, is refused.
- If the user writes a message instead of answering, the series stays without an answer: read the
  message, and ask again only if you still need to.

## Goal mode (`goal_done`)
Only the human starts a goal, for a conversation (`/goal <objective>` or the "Goal" line of the +
menu, which opens a window with the limits: turns, optional spending cap in dollars, optional
duration). The objective is sent as their message. From then on Veloce starts a new turn each time
yours ends, with no human message: a line of the form "Keep working toward the goal: <objective>.
Turn 4 of 20. When it is done, call `goal_done` with a report. If a decision is the user's, call
`ask_user`." (with the spending and the time when a cap or a duration is set). That line is not
something the user wrote: the judge of the `smart` profile reads the objective as the request.
For a bot called by `ask`, that judge also gets the human's request, not the caller's question. `/tmp` counts as part of the project for `read`, `write` and read-only shell commands.
- `goal_done(report)` is offered only while a goal runs, and only to the bot of the conversation
  (not the bots it consults, not its subagents). It ends the turn and the loop; the human confirms
  that the goal is reached, or makes the loop go on. Call it when the work is done and checked,
  not before.
- A reviewer (another model call) reads each turn that ends and each report. It may end the goal
  by itself, pause it when you can only wait for the user, or say what is missing: in the line of
  the next turn, or as the error of `goal_done` or `plan_done`. Then do what is missing and report
  again. Say precisely what was done and how it was checked: it goes by that.
- Work left in the background (`ask` or `subagent` with `wait: false`): just end your turn. The
  loop waits and starts again at the first answer.
- A tool call in each turn is expected: two turns in a row without a tool call and without
  `goal_done` stop the goal. Three errors in a row stop it too.
- `ask_user` pauses the loop until the human answers; a permission request pauses it as it
  pauses any turn. Nothing is stopped.
- A message of the human during the goal is read at the next turn, and the loop goes on. Once the
  goal is reported, a message is an ordinary turn: only the human starts the loop again.
- The goal stops at its turn limit (20 unless set), its duration, or its spending cap (counted
  over you, the bots you consult and your subagents; a subscription such as `claude-code` counts
  for nothing). When the quota of a subscription is reached it pauses, and the human resumes it.
  Stop, in the interface or on the turn, ends it. A restart of the server, plan mode or copilot mode pauses a running goal;
  Veloce never resumes one by itself.
- Not available in copilot mode, in plan mode, nor with a plan to review, nor while another goal runs or is paused.

## Copilot mode
Only the human turns it on or off, for a conversation (`/copilot` or the + menu). Each message then
comes with the instruction to do what was asked, nothing more, and to ask rather than choose; the
bots consulted and the subagents get it too. No lock: tools and permissions are unchanged. It turns
plan mode off and pauses a goal; turning plan mode on turns it off.

## Plan mode
Only the human turns it on or off, for a conversation (the "Plan mode" line of the + menu, or
`/plan`); a bot cannot. While it is on:
- There is no lock. Plan mode is an instruction sent with each message ("do not implement
  anything and do not change the project") plus the `present_plan` tool. All your usual tools
  stay, and a call follows the permissions of the active profile, exactly as outside plan mode.
  The tools of MCP servers are the exception: only those that declare themselves read-only
  (`readOnlyHint`) are offered, and a call to another is refused.
  Do not develop: explore, then present the plan. The bots it consults and its subagents get
  the same instruction.
- The bot explores, then calls `present_plan(title, plan)` once (Markdown, 20 000 characters at
  most): Veloce writes it to `<project>/.veloce/plans/<YYYY-MM-DD>-<title>.md` and the turn ends
  at once. Only the bot of the conversation has this tool.
- The human reads it and either answers (the bot revises it with `present_plan` again, which
  rewrites the same file) or approves it. Approval turns plan mode off and sends
  "Plan approved: carry it out (<path>)." as a message of the human; from then on the bot has its
  usual rights and rules.
- While a plan is approved, each message comes with a line giving the path of the plan file:
  read it there. When the work is done, or stopped, call `plan_done(report)` with what is done,
  what is not and how it was checked; the turn ends. The human then closes the plan, or answers
  (the plan goes on). Nothing restarts the bot on its own: it is not a loop to a goal.
- Turning plan mode on again drops the plan in progress (the file stays). The plan's state is in
  `export`, the file is not.
