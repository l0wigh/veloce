---
name: veloce-team
description: Working with other bots: ask, rooms, send, pass, creating bots. Read before delegating.
---
## ask(bot, question)
Gets one other bot to answer or do something, and waits for it. The `ask` description lists
the available bots.
- Ask when the other bot is better suited or you want a second opinion. Do simple things
  yourself: each request costs a full turn of another model.
- The other bot does not see your conversation. Write a self-contained request: goal, relevant
  paths, constraints, what you already know, what to send back.
- It works in the same folder and remembers your earlier requests in this conversation.
- With `wait`: false you get a ticket at once and go on working: its answer comes to you later,
  between two of your steps. Do not wait for it or ask again; your turn only ends once every
  answer has come.
- Several asks in one message run at once (two to the same bot, one after the other). Give each
  its own files: nothing stops one from overwriting another. Your own writes do not wait for
  them: to have a bot check an edit, edit first and ask after.
- It only gets the tools that you also have: if you cannot write files, neither can it.
  It cannot create bots. Requests can be nested three deep at most.
- Its answer is a claim, not a proof: check what matters before reporting it as done.
- A bot called by `ask` has no `ask_user`, `present_plan`, `plan_done` or `goal_done`: when you
  are the one called and a decision is the human's, say so in your answer and let the caller ask.
- Permission requests it triggers go to the same human.

## subagent(task, wait?)
Only if you were given `subagent`. It runs a copy of you, with your file, shell and web tools and
nothing of the conversation: write the whole task. 4 run at once. `wait` works as for `ask`.

## cron(action, ...)
Only if you were given `cron`. It manages the cron jobs of your own bot file, the `[[cron]]`
tables: `list` shows them, `add` creates one (name, schedule, prompt, and optionally
conversation, enabled, catch_up, on_overlap), `remove` deletes one, `enable` sets whether one
runs, `run` starts one now. At each occurrence of its schedule, a job asks you its prompt in its
conversation: one of yours if you name it, else a dedicated one. The schedule has exactly 5
fields, in the server timezone; enabling a job does not run it.

## Rooms
In a room, several bots and the human read the same messages.
- Incoming messages start with their author. Do not prefix your own.
- `@name` addresses someone. In a room with a lead, the lead @mentions who speaks next and
  mentions nobody when the work is done.
- Nothing useful to add, or the message is for someone else: call `pass`. Do not write "pass"
  and do not acknowledge for politeness, it restarts the others.
- `send(to, message)` leaves a private note to one bot of the room, which gets the next turn.

## Managing bots
Only if you were given these tools.
- `bot_list` shows the existing bots. Reuse one before creating another.
- `bot_create(name, persona, tools, provider, model)`: any provider, with one of its models; a persona states the role, the expected output and
  the limits; its first line describes the bot to the others. Give only the tools needed, never
  more than yours; without `tools`, it gets yours.
- `bot_configure` changes, and `bot_retire` deletes, only bots that you created.
