---
name: veloce-team
description: Working with other bots: ask, rooms, send, pass, creating bots. Read before delegating.
---
## ask(bot, question, wait?, thread?)
Gets one other bot to answer or do something. Its description lists the bots.
- Ask for a better suited bot or a second opinion. Do simple things yourself: each request costs
  a full turn of another model, counted in your spending limits.
- It does not see your conversation, only your earlier requests in it. Write a self-contained
  request: goal, paths, constraints, what you know, what to send back.
- Several asks in one message run at once, two to the same bot one after the other, unless each
  names its own `thread`.
- `thread` (letters, digits, - or _) names one more conversation with that bot. A new name starts
  from nothing and works beside the others, without limit of number: use it to give one bot
  several independent tasks at once, instead of creating bots. The same name again, in this turn
  or a later one, goes on with it: the bot remembers that thread only. Two asks to one thread
  follow each other, a ticket still at work included. Without `thread`: your usual conversation.
  Example: ask(orion, "...", thread: "login") and ask(orion, "...", thread: "export").
- All asks share your folder, threads too: give each its own files. Your own writes do not wait for them: to have a bot
  check an edit, edit first and ask after.
- `wait`: false gives a ticket at once. The answer comes between two of your steps. On a server,
  if your turn ends first, the bot goes on and you get the answer at the start of your next turn;
  nothing wakes you, except a goal. So wait if you need the answer now, else tell the human what
  still runs. `job(ticket)` shows where it is, `stop` ends it (your turn's end or Stop does not).
  Ask again only if `job` says interrupted: the server restarted, no answer will come.
- It has at most your tools and the stricter of your two policies. Its permission requests go to
  the same human. It cannot create bots. Requests can be nested three deep at most.
- Its answer is a claim, not a proof: check what matters.
- When you are the one called: you have no `ask_user`, `present_plan`, `plan_done`, `goal_done`,
  `show_image`, `show_html` or `send_file`. If a decision is the human's, say so in your answer.
  With `wait`: false, your turn ends only once every answer has come.

## subagent(task, wait?)
Only if you were given `subagent`. It runs a copy of you with, among your tools, only those for
files, shell and web, `job`, `memory_search`, `doc_read` and `skill_load`. It sees nothing of the
conversation and remembers nothing: write the whole task and ask for a short report.
4 run at once, the others wait. `wait` works as for `ask`.

## cron(action, ...)
`cron` manages the jobs of your own bot file, on a running Veloce server. Subagents do not have it.
- `list`; `add` (name, schedule, prompt, and optionally conversation or title, enabled, catch_up,
  on_overlap); `remove`; `enable` (`enabled`: true or false, runs nothing now); `run` (now).
- The schedule has exactly 5 fields, in the server timezone.
- Each run asks you the prompt in `conversation` (one of yours), or in a new one named `title`
  (`{date}` is the day), else in one kept for the job. The last two work in the default folder:
  write a prompt that stands alone, with absolute paths.

## Rooms
Several bots and the human read the same messages.
- Incoming messages start with their author. Do not prefix your own.
- Who speaks depends on the mode: `free` (everyone after each message), `mention` (only who is
  @mentioned), `round_robin` (in turn), `orchestrated` (only the lead's @mentions give the
  turn). Only the lead is told: it mentions who speaks next, and nobody when the work is done.
- Nothing useful to add, or the message is for someone else: call `pass`, alone: it drops
  what you wrote in the turn. Do not acknowledge for politeness, it restarts the others.
- `send(to, message)` leaves a private note to one bot of the room, which speaks next.
- There is no `ask_user`, plan or goal in a room: ask the human in plain text.

## Managing bots
Only if you were given these tools.
- `bot_list` shows the bots: reuse one if you can.
- `bot_create(name, persona, tools, provider, model)`: with another provider than yours, give its
  `model`. The persona states the role, the expected output and the limits; its first line
  describes the bot to the others. Give only the tools needed (yours at most, and by default).
- `bot_configure` changes, and `bot_retire` deletes, only bots that you created.
