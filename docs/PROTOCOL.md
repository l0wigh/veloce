# Protocole de `veloce serve`

JSON-RPC 2.0, un objet par message.

- **WebSocket** : `veloce serve` (`127.0.0.1:7878`, `--listen` pour changer). Le premier message doit être `{"jsonrpc":"2.0","id":0,"method":"auth","params":{"token":"…"}}`, avec le contenu de `~/.veloce/serve.token`. Pas de chiffrement : à distance, passer par un tunnel SSH ou un proxy TLS.
- **stdio** : `veloce serve --stdio`, une ligne par message, sans jeton.

## Méthodes

| Méthode | Paramètres | Résultat |
|---|---|---|
| `bot.list` | | noms des bots |
| `conversation.list` | | `[{id, bot, folder, title}]` |
| `conversation.create` | `bot`, `folder?` | la conversation |
| `conversation.open` | `conversation` | `{conversation, summary, history}`, puis les événements arrivent |
| `conversation.set_folder` | `conversation`, `folder` (ou `null` : dossier par défaut) | la conversation ; les clients reçoivent `closed` et le tour en cours est abandonné |
| `message.send` | `conversation`, `text` | `null` |
| `turn.cancel` | `conversation` | `null` |
| `permission.answer` | `conversation`, `call_id`, `allow` | `false` si la demande n'attend plus |
| `conversation.delete` | `conversation` | `null` ; efface définitivement |
| `bot.delete` | `bot`, `data` (bool) | changements dans les salons ; `data` efface aussi conversations et souvenirs |

Ces deux méthodes ne demandent pas de confirmation : c'est à l'interface de le faire.

Sans `folder`, le bot travaille dans le dossier par défaut (`default_folder` de la config globale, sinon `~/veloce-work`).

## Notifications

`{"method":"event","params":{"conversation":1,"type":…}}`, avec les types de `Event` dans `crates/veloce-proto/src/lib.rs` : `user_message`, `message_start`, `delta`, `tool_call_requested`, `judged` (avis du juge en profil `smart` : `call_id`, `allowed`, `reason`), `permission_asked`, `tool_result`, `delegated` (ce que fait un bot sollicité, dans `event`), `learned`, `compacted`, `warning`, puis `message_end`, `cancelled` ou `error` en fin de tour.

`{"method":"closed","params":{"conversation":1}}` : la conversation a été fermée (supprimée, ou un de ses bots l'a été) ; la rouvrir si elle existe encore.

`{"method":"lagged"}` : l'interface a pris du retard ; rouvrir la conversation.

Une demande de permission sans réponse est refusée après 10 minutes.

# Publier une mise à jour

Une fois : `minisign -G`, puis dans la config globale de chaque machine :

```toml
[update]
url = "https://exemple.org/releases/latest"
public_key = "RWQ…"
```

Pour chaque version, publier à cette adresse le binaire et sa signature :

```bash
minisign -Sm veloce-linux-x86_64 -t "veloce 0.2.0 linux-x86_64"
```
