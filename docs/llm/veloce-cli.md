# Veloce: commands and driving it from a program

Part of the Veloce reference (`veloce.md` lists the others).

## Commands

| Command | Effect |
|---|---|
| `veloce init` | creates the global config and example bots, never overwrites |
| `veloce bot list` | names and models |
| `veloce bot edit <name>` | opens `$EDITOR` (human) |
| `veloce bot rm <name> [--data\|--keep-data] [--yes]` | `--yes` alone keeps the data |
| `veloce chat <bot> [--new] [--conv N] [--folder d\|--no-folder] [--profile p] [--json]` | chat; a line `/reasoning <off\|low\|medium\|high\|max\|default>` sets how hard the model thinks for the rest of the chat |
| `veloce conv` | lists conversations |
| `veloce conv rm <id> [--yes]` | erases one conversation |
| `veloce conv folder <id> <dir>\|--default` | changes the working folder of a closed conversation |
| `veloce room new <name> --bots a,b [--mode m] [--lead a]` | creates a room |
| `veloce room run <name> --task "..." [--max-turns n] [--folder d] [--json]` | bots work alone |
| `veloce room join <name>` | follow and take part (human) |
| `veloce memory list`, `veloce memory search <q>`, `veloce memory forget <id>` | memory |
| `veloce skill list`, `veloce skill show <n>`, `veloce skill diff <n>`, `veloce skill rollback <n>` | skills |
| `veloce usage [--since 7d] [--bot b] [--room r] [--conv N] [--caller c] [--by bot\|model\|provider\|room\|conv\|caller\|day] [--json]` | tokens and cost; 30 days by bot and model |
| `veloce undo` | reverts `write`/`edit` of the last turn in this folder, not shell commands; a file changed since is left alone, and the path of its content from before the turn is shown |
| `veloce export <file> [--bots a,b [--skills x] [--level bot\|memory\|full]]` | backup, or bot pack |
| `veloce import <file> [--folder d] [--yes]` | restores a backup (empty install only) or adds a pack. A backup has the bots, personas, rooms, skills, documents of `docs/`, conversations (with the files sent and shown, 200 MB of sent files at most), memories, usage, background tickets and cron jobs. Not in it: keys, token, paired devices, push subscriptions, goals, undo points, kept processes, files given by `send_file` |
| `veloce clean` | erases everything but config, policy, token and `docs/`, attached files included; asks to type `erase` |
| `veloce serve [--stdio] [--listen addr]` | web interface and JSON-RPC |
| `veloce open [--port n]` | pairs and opens the browser of this computer (prints the link without a display) |
| `veloce pair [--port n]` | QR code, link and code for a phone or another computer; needs `[web] public_url` |
| `veloce web caddy --domain name [--port n]` | prints the Caddy site block and records `[web] public_url` |
| `veloce web nginx --domain name [--port n]` | prints the nginx server blocks and records `[web] public_url` |
| `veloce update [--check]` | installs the latest signed release |
| `veloce docs` | prints the whole reference (`veloce.md`, then the other `veloce-*.md`) |
| `veloce provider list`, `veloce provider models <p>` | providers (built-in ones need no config) and their models |
| `veloce provider add <p> --url u [--kind k] [--key-env V\|--no-key]`, `veloce provider remove <p>` | custom endpoints |
| `veloce provider key <p>` | saves a key in `env`; asked, or read from stdin |
| `veloce bot new [n] [--provider p --model m] [--persona t] [--tools a,b\|all\|none] [--policy x]` | creates a bot, with every tool unless told otherwise; a human is asked for what is missing |
| `veloce bot model [n] [--provider p] [--model m]` | changes provider and model |
| `veloce bot set [n] [--tools a,b\|all\|none] [--policy x] [--persona t] [--light-model m] [--judge-model m] [--can-create-bots true] [--reasoning off\|low\|medium\|high\|max\|default]` | changes settings; a menu without options |
| `veloce bot show <n>` | prints a bot's definition |
| `veloce init [--provider p] [--model m] [--no-bots] [--yes]` | global config and example bots (none with `--no-bots`); never overwrites |
| `veloce service install`, `veloce service uninstall`, `veloce service status` | `serve` as a systemd user service |
| `veloce doctor [--json]` | checks the installation; non-zero exit on error |
| `veloce uninstall [--purge] [--yes]` | removes service and binary; data kept unless `--purge` |
| `veloce login claude` | human only: signs in with the installed `claude` program |
| `veloce login mistral-vibe` | human only: runs `vibe --setup` (device flow, `VIBE_HOME` of Veloce), then shows the state; asks nothing of the model |
| `veloce login` | where each provider stands (connected, not connected, program missing), with the command to run next; never prints an account, an e-mail or a key |
| `veloce install claude [--force]` | human only: installs Claude Code with the official installer (`https://claude.ai/install.sh`, HTTPS only, into `~/.local/bin`, never `sudo`), then checks `claude --version`; does nothing if `claude` is found, unless `--force` |
| `veloce install vibe [--force]` | human only: installs Mistral Vibe with the official installer (`https://mistral.ai/vibe/install.sh`, HTTPS only: `uv`, then `vibe` and `vibe-acp` into `~/.local/bin`, never `sudo`); does nothing if both are found, unless `--force` |
| `veloce lang list`, `veloce lang template <code>` | translations of the interface (human) |
| `veloce voice status` | what listens and speaks, and the local engines of the voice |
| `veloce voice install <package>` | downloads and installs a local engine: `tinyasr`, `whisper`, `pocket` or `pocket-english` (human) |
| `veloce voice remove <package>` | removes a local engine and its files (human) |

## Driving Veloce from a program
- One-shot: `echo "question" | veloce chat <bot> --new --json --folder <dir>`. Each input line
  is one message; output is one event per line; the exit code is non-zero on error.
- Without a terminal every permission request is **refused**. Under `smart` (the default) a call
  the judge allows raises no request, so it runs unattended. To answer them, use `serve` and
  let a human decide.
- `room run` has no turn limit by default: set `--max-turns`.
- A conversation can be written by one process at a time.

`veloce serve --stdio` speaks JSON-RPC 2.0, one object per line (full description in
`veloce-protocol.md`; over WebSocket the first message must be `auth` with the content of
`serve.token`):
```
→ {"jsonrpc":"2.0","id":1,"method":"conversation.create","params":{"bot":"dev","folder":"/p"}}
← {"jsonrpc":"2.0","id":1,"result":{"id":3,"bot":"dev","folder":"/p","title":""}}
→ {"jsonrpc":"2.0","id":2,"method":"conversation.open","params":{"conversation":3}}
→ {"jsonrpc":"2.0","id":3,"method":"message.send","params":{"conversation":3,"text":"hi"}}
← {"jsonrpc":"2.0","method":"event","params":{"conversation":3,"type":"delta","id":1,"text":"Hello"}}
← {"jsonrpc":"2.0","method":"event","params":{"conversation":3,"type":"message_end",...,"cost_usd":0.0042}}
```
`message.send` during a turn reaches it after its current tool step; what it does not read makes
one next turn. Don't count one `message_end` per message: see `absorbed` in `veloce-protocol.md`.
`bot.get`, `bot.create`, `bot.update`, `provider.list`, `provider.models`, `provider.add`,
`provider.remove` and `provider.set_key` manage bots and providers (a key is never sent back).
`providers.status` says where each provider stands (the same checks as `veloce doctor`), `providers.install` installs `claude` (progress by `providers.install` notifications): both are for the human's interface, not for bots.
Other methods: `bot.list`, `conversation.list`, `conversation.set_folder`, `turn.cancel`, `permission.answer`,
`usage.summary` (filters and figures of `veloce usage`),
`conversation.delete`, `bot.delete` (deletions are not confirmed by the server).
The full list (models per conversation, plan mode, kept processes, spending limits, devices,
notifications, updates) and the events are in `veloce-protocol.md`.

