# `veloce serve` protocol

JSON-RPC 2.0, one object per message.

- **WebSocket**: `veloce serve` (`127.0.0.1:7878`, `--listen` to change it). The first message must be `{"jsonrpc":"2.0","id":0,"method":"auth","params":{"token":"…"}}`, with the content of `~/.veloce/serve.token`. No encryption: from a remote machine, go through an SSH tunnel or a TLS proxy.
- **stdio**: `veloce serve --stdio`, one line per message, no token.

## Methods

| Method | Parameters | Result |
|---|---|---|
| `bot.list` | | bot names |
| `usage.summary` | `since?` (`"30d"` by default; h, d, w), `bot?`, `room?`, `conversation?`, `by?` (`bot`, `model`, `provider`, `room`, `conv`, `day`; bot and model by default) | `{since, groups, total}`, as `veloce usage --json` |
| `conversation.list` | | `[{id, bot, folder, title}]` |
| `conversation.create` | `bot`, `folder?` | the conversation |
| `conversation.open` | `conversation` | `{conversation, summary, history}`, then the events arrive |
| `conversation.set_folder` | `conversation`, `folder` (or `null`: default folder) | the conversation; clients receive `closed` and the current turn is abandoned |
| `message.send` | `conversation`, `text` | `null` |
| `turn.cancel` | `conversation` | `null` |
| `permission.answer` | `conversation`, `call_id`, `allow` | `false` if the request is no longer waiting |
| `conversation.delete` | `conversation` | `null`; erases permanently |
| `bot.delete` | `bot`, `data` (bool) | changes to the rooms; `data` also erases conversations and memories |

These two methods ask for no confirmation: that is up to the interface.

Without `folder`, the bot works in the default folder (`default_folder` of the global config, else `~/veloce-work`).

In `usage.summary`, `since` in the result is a Unix time in seconds. `total` and each group have `calls`, `input`, `output`, `cache_read`, `cache_write`, `cost_usd` (`null` if no call has a price), `unpriced_calls` and `partial`; each group also has a field per grouping key (`null` outside any room or conversation).

## Notifications

`{"method":"event","params":{"conversation":1,"type":…}}`, with the `Event` types of `crates/veloce-proto/src/lib.rs`: `user_message`, `message_start`, `delta`, `tool_call_requested`, `judged` (the judge's verdict under the `smart` profile: `call_id`, `allowed`, `reason`), `permission_asked`, `tool_result`, `delegated` (what a consulted bot is doing, in `event`), `learned`, `compacted`, `warning`, then `message_end`, `cancelled` or `error` at the end of a turn.

`{"method":"closed","params":{"conversation":1}}`: the conversation was closed (deleted, or one of its bots was); reopen it if it still exists.

`{"method":"lagged"}`: the interface has fallen behind; reopen the conversation.

`message_end` may carry `cost_usd`: the US dollars spent by the turn, consulted bots included. It is absent if no call has a known price; `cost_partial: true` (absent otherwise) says that some calls are left out of it.

A permission request with no answer is refused after 10 minutes.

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
