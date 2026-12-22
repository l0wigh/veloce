# Reliability branch — changes in progress (durable tickets)

Status document for work happening on branch `fiabilite-tickets-durables` (base `01005c7`,
0.12.0). Written so that other conversations (cronjobs, …) can build on this API while the
branch is still in progress. Nothing on this branch is pushed without the human's explicit
agreement.

- Approved plan: `.veloce/plans/2026-12-22-version-fiabilit-t-ches-durables-et-reprise.md`
- Spec (contract of the five blocks): `../specs/fiabilite.md` (project folder, outside the repo)
- Changelog entries: `docs/PROGRESS.md` ("Reliability branch" sections)

## Where things stand

| Piece | Status |
|---|---|
| Lot 2a — ticket registry (storage only), commit `1521421` | committed and verified (tests re-run by athena) |
| Lot 2b — durable `ask`/`subagent` tickets (survive the calling turn, stoppable from any turn, restart, permission auto-refusal) | committed (`1184935`), reviewed by athena, targeted tests re-run green |
| Lot 2c — overview UI (state, result, Stop/Restart buttons) | committed (`dd22da0`), verified by athena (vitest 353/353, svelte-check 0/0) |
| Block 3 — process state `unknown` after a restart (keep processes) | committed (`186063f`), verified by athena; setsid descendant limit documented in PROGRESS.md |
| Block 4 — per-room cost grouping and optional room cap | committed (986c89b), verified by orion (targeted tests) |
| Block 5 — export/import proof incl. the `tasks` table | not started |

## API surface (for cronjobs and other conversations)

Storage, committed (lot 2a):

- SQLite table `tasks` in `veloce.db` (migration tested on an old database):
  `id INTEGER PRIMARY KEY` (ticket number, global, `max(id)+1`, never reused), `conversation`,
  `caller`, `target` (bot called, or `bot#n` for a subagent), `kind` (`ask` | `subagent`),
  `input` (truncated to 2000 chars, never exposed in `TaskInfo`), `state`, `result`,
  `is_error`, `created`, `ended`.
- `TaskStore` opened by `main.rs::server()`; every ticket still `running` at startup becomes
  `interrupted`. Never replayed automatically.

Proto (`crates/veloce-proto/src/lib.rs`, committed):

- `TaskState` (lowercase): `running` | `done` | `stopped` | `interrupted`.
- `TaskInfo { id, conversation, caller, target, kind, state, created, ended, result?, is_error? }`.
- `Pulse.tasks: Vec<TaskInfo>` — the tickets of the conversation, serialized only when non-empty.

RPC (`apps/veloce/src/serve/conv.rs` `METHODS`):

- `task.list` (conversation = current one, optional `state` filter) — committed (2a).
- `task.stop { id }` and `task.restart { id }` — committed (lot 2b).
  `task.restart` replays the stored `input` server-side as a NEW ticket; the interface never
  sends text to replay.

Bot tool `job` (lot 2b, committed): accepts a ticket of ANY turn of the same conversation —
read state, duration, truncated result; `stop: true` ends it. A ticket of another conversation is
refused with a clear message.

Semantics (lot 2b, committed):

- `ask`/`subagent` with `wait: false` on a server with the registry spawn a durable ticket on the
  runtime (tokio task + `AbortHandle` kept in `TaskStore`); the calling turn may end while tickets
  still run — it no longer waits for them.
- A result arriving while a turn of the conversation is active is delivered to it; arriving
  between turns, it is injected at the start of the next turn (one line per ticket, ticket order).
- `stopped` = ended on request (job stop / `task.stop` / UI); the abort really cuts the delegated
  turn. `interrupted` = the server stopped while it ran; explicit restart only.
- Permission request of a background ticket while no turn of the conversation is active: asked
  with the normal 600 s expiry, then refused automatically. Never a push, never a wake-up.
  (Being written into `docs/PROTOCOL.md` by the lot 2b work.)
- Costs are recorded in `usage` with `caller` = the bot that entrusted the ticket and
  `conversation` = the owner; existing turn/day caps apply to the delegated turn.

## Caveats while the branch is in progress

- Lot 2b is committed (`1184935`); the ticket-number collision found in review (turn-local numbers,
  per-turn from 1, vs durable numbers, global from 1) is fixed there with an A/B-proven
  non-collision test.
- No end-to-end scenario has been run yet (the plan requires one before the branch is done:
  a `wait: false` ask survives the calling turn, another turn sees and stops it, a restart does
  not replay it, etc.).
- The 13 `veloce-core` test failures + blocked `parallel.rs` are pre-existing on clean HEAD
  (proven by A/B on `1521421`), not caused by this branch.

## Parallel work, NOT on this branch

- Models fetched on demand per provider (no hardcoded lists): worktree
  `/home/debian/veloce-work/wt-modeles-dynamiques`, branch `modeles-dynamiques` from `master`.
  API providers already fetch `/models` via `provider.models`; the remaining hardcoded lists
  are `vibe-acp` and the `claude` program (kept as documented fallback if they offer no
  listing), plus the UI default-model suggestions.
