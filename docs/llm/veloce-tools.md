# Veloce: tools

Part of the Veloce reference (`veloce.md` lists the others).

The tools, as named after `-`, in `--tools` and in the protocol, and what each gives the model:

| In `tools` | Model tools |
|---|---|
| `read`, `write`, `edit`, `glob`, `grep`, `http_fetch` | same names |
| `read` | also `show_image` (shows a PNG, JPEG, GIF or WebP of the folder to the user, 10 MB at most, under the rules of `read`; not for subagents or consulted bots) |
| `shell` | `shell`, and `job` (read or stop a background command or a kept process) |
| `ask` | `ask` (consult another bot) |
| `subagent` | `subagent` (run copies of the bot, 4 at once per turn) |
| `memory` | `memory_save`, `memory_search`, `memory_forget` |
| `skills` | `skill_write`, and `skill_load` for all skills |

Always present: `skill_load` for the built-in `veloce-*` skills, and `doc_read` (lists and
reads the shared documents). When relevant: `recall`
(old messages), `send` and `pass` (rooms), `bot_create`, `bot_configure`, `bot_list`,
`bot_retire` (`can_create_bots = true`). A bot consulted through `ask` gets the intersection of its tools
and the caller's.

Calls a model makes in one message run at the same time where their order cannot matter: `ask`
calls run together and beside the other tools (two to the same bot one after the other, so that
it remembers), and reads (`read`, `glob`, `grep`, `recall`) run together. Anything else (write,
shell, network, memory…) waits for the calls before it other than `ask`, and what follows it
waits for it. A write does not wait for a bot asked before it: put it in a later message if it
must. Bots share the folder: two that edit the same files can undo each other's work.

`ask` with `"wait": false` returns a ticket at once: the bot goes on, and the answer is given to it
between two of its steps, its turn ending only once every answer has come. Stopping the turn stops
the bots still at work. Asks of the same bot still follow each other, in the order they were made.

`shell` takes `timeout` in seconds (120 by default, 1800 with `"wait": false`), bounded by
`[shell] max_timeout` (7200 by default) and, for a command waited for, by 1800. A command that
reaches it, or that is stopped, gives the output it had written; a long output keeps its start
and its end. With `"wait": false` the permission is asked first, then the bot gets a ticket,
numbered with those of `ask`, and goes on as above. `job(ticket)` shows the last lines and the
time of one of its own commands of the turn, `job(ticket, stop: true)` ends it. Without `keep`,
nothing outlives the turn: its end or a stop kills the whole process group.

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


## `/skill` messages
A message that starts with `/name`, `name` being a skill the bot can load (the built-in
`veloce-*`, and the others if it has `skills`), reaches the model with one more line asking it to
load that skill. The web interface offers them after `/`, and files of the folder after `@`
(this only inserts the path into the text).

## Plan mode
Only the human turns it on or off, for a conversation (the "Plan mode" line of the + menu, or
`/plan`); a bot cannot. While it is on:
- There is no lock. Plan mode is an instruction sent with each message ("do not implement
  anything and do not change the project") plus the `present_plan` tool. All your usual tools
  stay, and a call follows the permissions of the active profile, exactly as outside plan mode.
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
