# Web interface

Svelte 5 (runes) + TypeScript + Vite. One code base for desktop and phone; the
server is the one that served the page. Contract: `../../docs/PROTOCOL.md`.

`bun install`, then `bun run dev | check | test | build`. In development, run
`veloce serve --listen 127.0.0.1:7879`: Vite forwards `/api`, `/ws`, `/health`.

`bun run e2e` drives the built interface against a real `veloce serve` with a
throwaway home (`e2e/`); once, `bunx playwright install chromium-headless-shell`.

## Who owns what

| Folder | Screens and paths |
|---|---|
| `src/routes/pair/` | `Pair` (shown to any unpaired browser), `Devices` (`/settings/devices`) |
| `src/routes/conversations/` | `Conversations` (`/`), `NewConversation` (`/new`) |
| `src/routes/chat/` | `Chat` (`/c/:id`) |
| `src/routes/permissions/` | `PermissionsModal`, mounted once by the shell |
| `src/routes/bots/` | `Bots` (`/bots`), `BotEditor` (`/bots/new`, `/bots/:name`) |
| `src/routes/settings/` | `Settings` (`/settings` and its categories), `FirstRun` (`/setup`) |

A screen track replaces the files of its folder and adds what it needs there.
The paths are in `src/lib/shell/routes.ts`; keep the names above. `src/lib/` is
shared: do not edit it from a screen.

## Writing a screen

```svelte
<script lang="ts">
  import { chats, session } from "../../lib/stores";
  import { Button, Page, showError } from "../../lib/ui";
  import { t } from "./messages";

  let { params }: { params: { id: string } } = $props();   // the `:id` of the path
  const id = $derived(Number(params.id));
  $effect(() => void chats.open(id));
  const view = $derived(chats.views[id]);
</script>

<Page title={t("title")} back="/">
  …
  {#snippet footer()}
    <Button onclick={() => chats.cancel(id).catch(showError)}>{t("stop")}</Button>
  {/snippet}
</Page>
```

- A screen is re-created when the path changes. Navigate with
  `router.navigate(path)` or `<a href onclick={router.follow}>`.
- **Words**: your `messages.ts`, `messages(en, fr)` from `lib/i18n`, then
  `t("key", { n })`; `isOne(n)` picks a plural, `formatTime(unixSeconds)`
  formats a date. Plain words, no jargon.
- **Errors**: `action().catch(showError)`; `errorText(e)` to show one in place.
- **Capabilities**: hide what `session.can("method")` denies.

## Stores (`lib/stores`)

- `session`: `auth`, `device`, `status`, `info` (`default_folder`, `version`),
  `can()`, `pair(secret, name?)` (throws `HttpError` 403/429).
- `conversations`: `list`, `loaded`, `state(id)`, `get(id)`, `create`, `rename`,
  `setFolder`, `setReasoning`, `setModel`, `remove`, `refresh`.
- `chats`: `open(id)`, `views[id]` (`conversation`, `summary`, `items`,
  `running`, `loading`, `error`), `send`, `cancel`, `undo`, `answer`, `pending`
  (every waiting permission request, all conversations).
- `bots`: `names`, `loaded`, `get`, `create`, `update`, `remove`.
- `drafts`: what is not sent yet: the typed text (`text(id)`, `setText`) and
  the files (`of(id)`, `add`, `remove`), images written again without metadata
  (`lib/files/shrink.ts`) and uploaded at once (`lib/files/upload.ts`).
  `discard(id)` when the conversation is deleted.
- `prefs`: `locale`, `theme` (`nocturne`, `daylight`, `system`), `avatarPack`.
- `ui.permissionsOpen`.
- `client`: `call(method, params)` for the rest (`usage.summary`, `fs.list`,
  `provider.*`, `device.*`, `pairing.create`), `onNotification(fn)` (returns the
  unsubscribe, so `$effect(() => client.onNotification(…))`).

`chats.load(id)` shows the history, then applies the events the server replays
of the running turn; those received before the answer are dropped, the history
and the replay holding them.

`chats.views[id].items` are `user`, `turn`, `warning` and `error`. A turn holds
`blocks`: `text`, `reasoning`, `tool` (with `result`, `judged`, `permission`,
and `delegated`, itself a turn), `delegated`, `learned`, `warning`, `error`,
`compacted`. A background `ask` keeps its block open past the turn part it is in (a message cuts a turn): events are routed to their block by `call_id`. See `lib/stores/transcript.ts`.

## Components (`lib/ui`)

`Page` (header, scrolling column, `footer`), `PageHeader`, `Button`
(`variant`, `small`, `block`, `busy`), `Card`, `Chip`, `Input` (`label`, `error`,
`multiline`), `Select`, `Checkbox`, `EffortSelect` (thinking level), `Modal`,
`await confirm({ title, message, danger })`, `toasts.show()`, `Spinner`,
`EmptyState`, `Icon`, `Markdown` (all model text goes through it), `QrImage`
(for `pairing.create`), `Avatar bot state size`. Global classes: `stack`, `row`,
`muted`, `mono`.

Another avatar pack is a component taking `AvatarProps`, added to
`lib/avatar/registry.ts`.

## Rules

- Colours, radii, spacing and fonts come from `lib/theme/tokens.css`.
- One layout: CSS adapts it (`max-width: 799px` is the phone).
- Strict Content-Security-Policy: no `{@html}`, no `innerHTML`, no `style="…"`
  attribute (use a class or `style:prop={…}`), no `transition:`/`animate:`
  (they inject styles), nothing loaded from another server.
- Few dependencies: `marked` and `dompurify` only.

## For the server

The build in `dist/` needs no inline script. The page is expected to work with:
`default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:;
connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self';
frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types
svelte-trusted-html dompurify veloce`.
`sw.js` and `index.html` must not be cached long; `assets/*` can be for good.
`.webmanifest` is `application/manifest+json`.

## Service worker

`src/pwa/sw.js` (built with the list of built files) caches the interface's own
files, the page included: it opens without waiting for the network. `lib/pwa.ts` registers it, checks
for a new one when the connection comes back or the page is visible again, and
reloads an open page once when a new worker takes over (`controllerchange`,
not on the very first install).
