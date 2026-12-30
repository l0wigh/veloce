# Veloce: web interface

Part of the Veloce reference (`veloce.md` lists the others).

`veloce serve` serves the interface and the WebSocket on one port (`127.0.0.1:7878`), from the
same binary: the interface always matches the server. Run it as a service with
`veloce service install` (`install.sh --service`). On a server, `loginctl enable-linger` keeps it
running after logout.

- This computer: `veloce open`. Elsewhere: an HTTPS reverse proxy (`veloce web caddy --domain
  name`, which records `[web] public_url`), then `veloce pair`. Step by step:
  `docs/VPS.md` in Veloce's repository (not among the shared documents).
- Every browser is a paired device with its own cookie; no right comes from being on the
  loopback. A link or code is single use (60 s for `open`, 5 minutes for `pair`). Devices are
  listed, renamed and revoked in the interface (no command for it); one unused for 90 days
  expires.
- Only the hosts `127.0.0.1`, `localhost`, `[::1]` (with the port) and that of `public_url` are
  accepted. `serve` reads `public_url` when it starts.
- Settings (`/settings`) is a list of categories, each with its page: Appearance, AI providers,
  MCP servers, usage, spending limits, devices and notifications, application (install, version,
  updates).
- Subscription limits: when a bot or a conversation uses `claude-code` or the built-in
  `opencode-go`, a gauge shows the most used window (sidebar on a computer, page header on a
  phone). In a conversation it is that of the provider that answers there, and there is no gauge if
  that provider has no such plan; elsewhere, that of the most used plan. A click lists the windows
  (5 hours, week, and month for OpenCode Go) and their resets. It follows the end of each turn.
  "Unavailable" means that the provider reported nothing, not 0 %.
- Settings also holds the MCP servers (add, test, sign in, which bots may use them): see
  `veloce-mcp.md`. An OAuth sign-in comes back to `<public_url>/api/mcp/oauth/callback`.
- A paired device can do all that the interface does: approve tool calls, create bots, store API
  keys. Treat it like a login to the machine.
- With no bot, the interface starts a first-run assistant (`/setup`): choice of the AI, connection
  (API key checked before it is stored; Claude or Mistral subscription, signed in from the page;
  Ollama if it already runs with a model), first bot, first conversation. "Later" leaves it; the
  conversations page offers to resume.
- The sign-in to a subscription runs the provider's own program on the server: `claude auth login`
  (the human pastes the code that Claude shows) or `vibe-acp` (a code to confirm on Mistral's
  page). `[web] claude_sign_in = false` turns off the one of Claude; `veloce login claude` stays.
  `install.sh --service` without `--provider` or `--model` creates no example bot.
- The interface installs on a home screen ("Add to Home screen"); it needs HTTPS, except on
  this computer.


### Notifications
Each device can turn on notifications in the interface (Settings, devices and
notifications; HTTPS needed, except on this computer). One is sent when a permission is asked (consulted bots and subagents
included), when a turn ends or fails, when a plan is ready for review and when a plan report is
ready; none if the page shows that conversation and was used in the last 2 minutes. It holds
the bot's name and a fixed text, never the content of the conversation. Keys and subscriptions
are in `push.json` in the global directory, in no export.
