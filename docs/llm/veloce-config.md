# Veloce: configuration files

Part of the Veloce reference (`veloce.md` lists the others).

`config.toml` (global only):
```toml
# default_folder = "~/veloce-work"   # top-level key, before any table; not $HOME or above

[providers.anthropic]
kind = "anthropic"              # anthropic | openai (any compatible API) | gemini | claude-code | opencode-zen | mock
api_key_env = "ANTHROPIC_API_KEY"   # name of an environment variable, never the key itself
# base_url = "..."              # required for kind = "openai"
# session_header = "x-..."      # openai, opencode-zen: header carrying the conversation id
# requests_per_minute = 50

[shell]                         # optional
max_timeout = 7200              # longest `timeout` of a shell command, in seconds

[search]                        # optional
provider = "exa"                # engine of `web_search`: exa (default, DuckDuckGo if it fails) | duckduckgo | none (no `web_search`)

[mcp.github]                    # optional, one table per MCP server: see veloce-mcp.md
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env_from = ["PATH", "HOME", "GITHUB_PERSONAL_ACCESS_TOKEN"]   # names only, never values

[update]                        # optional
url = "https://example.org/releases/latest"
public_key = "RWQ..."           # minisign
```

Among the built-in providers, `opencode` (OpenCode Zen) and `opencode-go` (OpenCode Go) share
the key `OPENCODE_API_KEY`. `opencode` has kind `opencode-zen`: `claude-*` models go to
`/messages`, `gpt-*` to `/responses`, the others to `/chat/completions`. A `[providers.opencode]`
declared with `kind = "openai"` only reaches the latter.

The built-in `mistral` provider (kind `openai`, `https://api.mistral.ai/v1`) reads
`MISTRAL_API_KEY`: calls draw on the API allowance of the Mistral account.

A key of `config.toml` that Veloce does not know is ignored, not an error: `veloce serve` logs
it at start and `veloce doctor` shows it as a warning (`unknown field "foo" in [web]`). A wrong
type or a bad value is still an error. Bot, room and policy files stay strict.

### Mistral with a Vibe subscription (`mistral-vibe`)
```toml
[providers.mistral-vibe]
kind = "mistral-vibe"           # no API key; runs the installed `vibe-acp` program
# command = "vibe-acp"
```
- Calls draw on the Vibe allowance of the Mistral account (a share of the plan, in per cent), not
  on the API: there is no price per token, so `veloce usage` has no cost for them. Models:
  `mistral-5-0-flash` (default), `mistral-5-0-nano`, `mistral-large-4-0`, `zai-glm-5-3`,
  `zai-glm-5-3-flash`, `deepseek-v4-1-flash-1017`.
- The program is installed with `veloce install vibe` (or the Install button of Settings: `uv`, then
  `vibe` and `vibe-acp` in `~/.local/bin`); the human signs in once with `veloce login mistral-vibe`
  (`vibe --setup`, device flow). Veloce keeps its own `VIBE_HOME`, `~/.config/veloce/mistral-vibe`
  (or under `XDG_CONFIG_HOME`), apart from any other Vibe of the machine. Veloce never reads a token:
  the state is "connected" when `oidc_tokens.json` exists there and is not empty. It hides
  `MISTRAL_API_KEY` and `VIBE_AUTH_MECHANISM` from the program, and writes the `config.toml` of that
  home (no update check, no telemetry, no tool of Vibe's own, only Veloce's).
- Settings shows the share used and the reset date (`Vibe plan: 12% used, resets on 22 Jan 2027`),
  read with the `/usage` command of Vibe, which it answers itself without calling the model: at most
  once every 10 minutes, in the background, only when connected. At 100 % without pay-as-you-go, Vibe
  pauses until the reset and the bots on `mistral-vibe` fail with a limit error; with pay-as-you-go,
  usage past 100 % is billed.
- Tools: Vibe hides MCP tools behind its tool search (2 extra model calls, once per session) and
  caches each server's tool list for 24 h; Veloce gives each tool set its own `--tools` fingerprint
  and names the real tools (`veloce_<tool>`) in the first message, so small models do not call
  Vibe's own `bash`.
- Limits: a start-up of a few seconds per conversation, then the session is kept; personal use only.
  Linux only.

### Prices
The cost of each model call is computed when it is recorded, in US dollars. OpenCode publishes
its prices in `/models` (hourly factors included): they are kept in `~/.veloce/prices/`,
refreshed in the background after a day and ignored after a week. For another provider, or to
override them, in `config.toml`:
```toml
[prices."openrouter/anthropic/claude-sonnet-5-5"]   # "provider/model"
input = 3.0          # $ per million tokens
output = 15.0
cache_read = 0.3     # optional; without it, a call that reads the cache has no cost
cache_write = 3.75   # optional; same for writes
```
An entry replaces the published price entirely. A call without a known price (or reporting no
tokens, or through `claude-code`) has no cost: `veloce usage` then marks the total as partial.
Calls already recorded are never priced again. In a chat or a room, the line ending a turn
shows its cost when known, consulted bots included (`≥ … (partial)` if some calls have none).

### Claude with a subscription (`claude-code`)
```toml
[providers.claude-code]
kind = "claude-code"            # no API key; runs the installed `claude` program
# command = "claude"
```
- The program is installed with `veloce install claude` (or the Install button of Settings); the human signs in once with `veloce login claude`. Veloce never reads or stores a token, and
  hides `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN` from `claude`.
- Bots use Veloce's tools under Veloce's policy; Claude Code's own tools and settings are off.
  Settings managed by a machine administrator still apply.
- Limits: the subscription's quotas, a start-up of a second or two, personal use only (do not
  share a `serve` signed in to your account). Linux only.

`bots/<name>.toml` (names: letters, digits, `-`, `_`; unknown keys are an error):
```toml
name = "dev"
provider = "anthropic"          # a key of [providers]
model = "claude-sonnet-5-5"
persona = "dev"                 # personas/dev.md; its first line describes the bot to others
# role = "Lead Dev"             # a few words shown after its name and given to the other bots; one line, 40 chars at most
tools = ["all", "-http_fetch"] # every tool but these; ["all"]: everything; []: none
policy = "auto"                 # strict | auto | smart (default) | yolo
                                # /tmp is a work area like the project (read; write from auto); `smart`'s judge sees the human's request (2000 chars), also for bots called by `ask`
can_create_bots = false
# max_tokens = 8000
# context_window = 200000       # 400000 by default, whatever the model: set it for a smaller one; compaction starts at 70 %
# light_model = "..."           # same provider, used for summaries and reflection
# reflect_every = 10            # also after long work or an error overcome; 0 disables; needs `skills` or `memory`
# judge_model = "..."           # same provider; judges calls under `smart`, and reviews goals
# mcp = ["github"]              # servers of `[mcp.<name>]` it may use (see veloce-mcp.md)
# parent = "lead"               # set by bot_create
# reasoning = "high"            # off | low | medium | high | max; absent: the model's default
```

`tools` says what is cut, so that a tool a later Veloce brings is on by itself and one that was
cut stays cut. `["all"]` is every tool, `["all", "-shell"]` all but those (an unknown `-name` is
ignored), `[]` or nothing is none, later tools included. A `-name` without `all` is an error. A
list of names, as written before, gives those tools and those that came after that form (today
`subagent`); the file takes the new form the next time the bot is saved, not before.
`can_create_bots` stays off unless turned on. An older Veloce (0.4.0) does not know `all`:
there the bot, and a room it is in, fail to open with `unknown tool: all`, while Veloce and the
other bots run; `veloce bot set <name> --tools ...` repairs it.


Under `policy = "smart"`, a model (`judge_model`, else `light_model`, else `model`) reviews
each call that would ask the human: it either allows it or passes the question on, it never
refuses. Explicit `ask` rules, writes to git or Veloce configuration and fixed denials never
go through it. Its verdict is the `judged` event. The same model reviews the goals of the bot
(goal mode), under any policy.

### Cron jobs ([[cron]])

A bot file may declare cron jobs, one `[[cron]]` table per job, after the top-level keys (unknown keys are an error, as elsewhere in the file):

```toml
[[cron]]
name = "standup"                # unique within the bot, no "/"; the job id is <bot>/<name>
schedule = "0 9 * * MON-FRI"   # exactly 5 fields, in the server's time zone
prompt = "Give the day's priorities."  # what the bot is asked at each run; not empty
# conversation = "42"           # id or title of a conversation of this bot
# title = "Report ({date})"     # instead: a new conversation at each run
# enabled = true                # whether the job runs
# catch_up = false              # replay an occurrence missed while the server was down
# on_overlap = "skip"           # skip | allow: what if the previous run still goes
```

- `conversation`: id or title of an existing conversation of this bot; the runs write there and it is never purged. Absent, or naming none of this bot, the job keeps its own: a dedicated conversation titled `cron: <name>`, created at the first run and reused after. In it, the messages beyond the last 200 that a summary already covers are purged at each run: what the model still reads is never cut. A deleted conversation frees the job, which creates a dedicated one at its next run.
- `title`: each run opens a new conversation with this title, where `{date}` is the day of the run (`2026-12-31`, in the server's time zone); none is ever deleted. Refused together with `conversation`.
- `enabled` (default true): false keeps the job and its history but runs nothing. Enabling a job runs nothing either: it gets a next run from now.
- `catch_up` (default false): true runs once, at the first watcher tick after a startup, an occurrence that passed while the server was down; false computes the next run from now and replays nothing.
- `on_overlap` (default `skip`): `skip` skips an occurrence whose previous run is still going (only the next run moves); `allow` starts a run anyway.

Each run asks the bot its `prompt` as a durable ticket of kind `cron` (see `PROTOCOL.md`), and the cron tickets of the conversation beyond the last 50 are purged. The tables are synced into the database at every server start: a table removed from the file disables its job, history kept. The `cron` tool and the `cron.*` methods write the file as well, so their changes survive a restart; `bot.update` keeps the tables of the file whatever it is sent. A schedule has exactly 5 fields: no seconds, no year, no `@hourly`; it must occur again (`0 0 31 2 *` never does). A name is not empty, without `/` or control character. In the file, a table with an invalid name, schedule or prompt is left out alone at startup (logged) and the job it declared is disabled; the other jobs of the file are still synced. An unknown key, a missing `name`, `schedule` or `prompt`, or another `on_overlap` value is an error of the whole bot file, as elsewhere. Deleting a bot deletes its jobs. A bot file with an error leaves out this bot alone, with a warning on the Bots page, in the log of the server and in `veloce doctor`; the other bots work.

Upgrade note: a version older than this one refuses a bot file with `[[cron]]` tables, and the whole configuration with it. Before going back, remove the tables (or restore `bots/` from a backup).

`rooms/<name>.toml`:
```toml
bots = ["lead", "dev"]
mode = "orchestrated"           # free (default) | mention | round_robin | orchestrated
lead = "lead"                   # required for orchestrated
```

`policy.toml` (precedence deny, ask, allow; `pattern` is a glob on the command, URL, path
relative to the folder, or bot name):
```toml
[[rules]]
tool = "shell"
pattern = "cargo test*"
action = "allow"                # an allow rule never covers a compound command
```
`tool = "keep"` rules are about the commands started with `keep`. A tool of an MCP server is
`tool = "mcp__<server>__<tool>"`, and `tool = "mcp__<server>"` covers the whole server (see
`veloce-mcp.md`).
Secret files and the global directory are always denied to tools (`doc_read` only reaches
`docs/`).

`SKILL.md`: front matter `name`, `description` (one line, shown in every prompt), then
markdown. Names starting with `veloce-` are reserved for the built-in skills.


### Voice
`[voice.input]` (listening) and `[voice.output]` (speaking), global `config.toml` only. Each
side is chosen without the other: `engine` is `local`, `openai` or `browser`, with `language`
(`fr`), `voice` (`output` only), and for `openai` its `url`, `api_key_env`, `model`. Nothing ever
falls back from one engine to another: the human's voice does not leave for a third party
without a word.

A bot may have its own voice, `voice = "jean"` in its bot file, before its tables (`[[cron]]`,
`[appearance]`), or in its settings page. Local engine only: `estelle`, `jean`, `cosette`,
`marius`, `eponine`, `javert`, `fantine` or `charles`. Without it, or with a name Veloce does not
have, the bot speaks with the general voice.

```toml
[voice.input]
engine = "local"
language = "fr"

[voice.output]
engine = "openai"               # local | openai | browser
url = "https://api.example.org/v1"
api_key_env = "SOME_KEY"        # name of a variable, never the key
model = "tts-1"
voice = "alloy"
```

Nothing is installed by default. The local engines are installed by the human. To listen, one is
enough: `veloce voice install tinyasr` (TinyASR, 66 MB: French, English, German, Spanish, Italian,
Portuguese) or `veloce voice install whisper` (Whisper base, 92 MB, slower and less accurate, but
nearly every language). With both, TinyASR listens to its languages and Whisper to the others,
unless `package = "whisper"` in `[voice.input]` says otherwise. To speak, one package per language of
Pocket TTS (280 MB each): `veloce voice install pocket` (French) and `veloce voice install
pocket-english`, on Linux x86-64 only, into `~/.veloce/voice/`. One language is enough. With both,
each sentence is said in its language, French when in doubt. A local engine runs only while a call uses it and is stopped
after 5 minutes without use; the sound is never kept on the server. Credit: Pocket TTS and its
voices by Kyutai, CC BY 4.0; TinyASR by Telegram, Apache 2.0; Silero VAD, whisper.cpp and Whisper, MIT.

### Spending limits
Set by the human in the web interface (Settings, "Spending limits"), kept in `spending.json` in the
global directory (no tool can touch it; no command, no `config.toml` key):
- an amount per turn and one per day, in US dollars, each optional (none: no limit; 0: no billed
  call). The day starts at midnight in the server's time zone and adds up the calls with a known
  price. Bots on `claude-code` have no price, so no amount applies to them.
- `max_steps`: the tool steps a turn may take, 200 by default (1 to 1000), for every bot. The
  bots consulted through `ask` and the subagents get the same number, each counting its own.

A limit is checked before each model call. A turn stopped by one ends with an error that names
the limit; its work stays in the history. If `spending.json` cannot be read, billed calls are
refused until the human sets the limits again. A bot cannot raise a limit: tell the human which
one stopped you.
