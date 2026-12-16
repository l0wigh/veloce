# `veloce serve` protocol

JSON-RPC 2.0, one object per message.

- **WebSocket**: `veloce serve` (`127.0.0.1:7878`, `--listen` to change it). The first message must be `{"jsonrpc":"2.0","id":0,"method":"auth","params":{"token":"…"}}`, with the content of `~/.veloce/serve.token`. No encryption: from a remote machine, go through an SSH tunnel or a TLS proxy.
- **stdio**: `veloce serve --stdio`, one line per message, no token.

## Methods

| Method | Parameters | Result |
|---|---|---|
| `bot.list` | | bot names |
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

## Notifications

`{"method":"event","params":{"conversation":1,"type":…}}`, with the `Event` types of `crates/veloce-proto/src/lib.rs`: `user_message`, `message_start`, `delta`, `tool_call_requested`, `judged` (the judge's verdict under the `smart` profile: `call_id`, `allowed`, `reason`), `permission_asked`, `tool_result`, `delegated` (what a consulted bot is doing, in `event`), `learned`, `compacted`, `warning`, then `message_end`, `cancelled` or `error` at the end of a turn.

`{"method":"closed","params":{"conversation":1}}`: the conversation was closed (deleted, or one of its bots was); reopen it if it still exists.

`{"method":"lagged"}`: the interface has fallen behind; reopen the conversation.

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
