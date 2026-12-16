# Veloce — plan du harnais IA multi-bots (v0.1 CLI)

## Contexte
On veut construire le cœur d'un système de bots, sans interface graphique pour l'instant.
- Le cœur ne contient aucune interface : chaque interface (CLI aujourd'hui, puis TUI, web, desktop, mobile) se branche dessus via un protocole unique.
- Les bots sont les seuls acteurs. Les humains sont des participants des conversations, pas un mode « assistant » à part.
- Les conversations entre bots passent en premier, sans limite par défaut.
- Le contexte envoyé au modèle reste minimal, pour consommer peu de tokens.
- La mémoire est d'abord simple, mais branchable : une interface générique permettra de brancher plus tard des systèmes comme Otcho ou Mnemosyne.
- Les bots s'améliorent eux-mêmes grâce à des skills locaux (par projet) et globaux.
- Il y a un mode auto souple mais sécurisé pour les commandes et les appels d'outils.
- Le contexte est compacté sans perte.

Choix déjà faits : cœur en **Rust**. « Update rapide » veut dire **mise à jour automatique du binaire** + **rechargement à chaud de la config, des bots et des skills**. La v0.1 couvre les 4 blocs : multi-bot, tools et mode auto, mémoire et compaction, skills et auto-amélioration.

Le dossier `/home/debian/veloce` est vide : on part de zéro.

## Objectifs de performance (non négociables)
- Démarrage à froid < 15 ms, binaire unique < 15 Mo, RAM au repos < 30 Mo.
- Surcoût du harnais < 1 ms par tour (hors réseau). Streaming de bout en bout.
- Prompt système de base < 400 tokens. Les outils et skills sont décrits par une ligne chacun, et le contenu complet n'est chargé qu'à la demande.

## Architecture

```
            ┌──────── interfaces (clients légers) ────────┐
            │ CLI (v0.1) │ TUI ratatui │ Web/Tauri 2 (desktop+mobile, même UI) │
            └──────────────┬──────────────────────────────┘
                 Protocole Veloce (JSON-RPC 2.0 + flux d'événements)
                 transport : in-process (canal) | stdio | WebSocket
            ┌──────────────┴──────────────────────────────┐
            │                 veloce-core                  │
            │  Runtime d'acteurs (tokio) : 1 bot = 1 acteur │
            │  Rooms / bus de messages / ordonnanceur       │
            ├──────┬────────┬─────────┬────────┬──────────┤
            │provid│ tools +│ memory  │context │ skills   │
            │ ers  │ policy │ (trait) │+compact│ +reflect │
            └──────┴────────┴─────────┴────────┴──────────┘
                     stockage : SQLite (WAL + FTS5), config TOML/MD
```

### Workspace Cargo (`/home/debian/veloce/`)
| Crate | Rôle |
|---|---|
| `crates/veloce-proto` | Types du protocole (commandes, événements, `BotSpec`, `Message`). serde. Aucune dépendance lourde : c'est le contrat partagé par toutes les interfaces, et on pourra générer les types TS avec `ts-rs` pour le web/Tauri. |
| `crates/veloce-core` | Runtime : acteurs bots, rooms, bus d'événements, ordonnanceur des tours, boucle agentique (modèle → tools → modèle). |
| `crates/veloce-providers` | Trait `Provider` + implémentations ci-dessous. Format interne unifié : messages, tool calls, streaming, usage. |
| `crates/veloce-tools` | Trait `Tool` + outils intégrés + client MCP (plus tard). |
| `crates/veloce-policy` | Moteur de permissions du mode auto, sandbox, checkpoints. |
| `crates/veloce-memory` | Trait `MemoryStore` + backend SQLite/FTS5 par défaut. |
| `crates/veloce-context` | Construction du contexte minimal + compaction. |
| `crates/veloce-skills` | Chargement des skills, index, versions, réflexion. |
| `crates/veloce-store` | SQLite partagé : transcripts bruts, événements, mémoire, versions. |
| `apps/veloce` | Binaire unique : CLI (clap) + `veloce serve` + `veloce update`. |
| plus tard : `apps/tui`, `apps/ui` (front web unique pour le web, Tauri desktop et Tauri mobile) | |

**Pourquoi les interfaces seront faciles à ajouter :** le cœur ne fait qu'émettre des événements (`MessageDelta`, `ToolCallRequested`, `PermissionAsked`, `BotCreated`, …) et recevoir des commandes. La CLI v0.1 passe déjà par ce protocole, via un transport in-process. Chaque nouvelle interface est donc un simple client.

### Arborescence des données
- Global `~/.veloce/` : `config.toml` (providers, clés via variables d'environnement ou keyring), `bots/*.toml`, `personas/*.md`, `skills/<nom>/SKILL.md`, `veloce.db`.
- Projet `<repo>/.veloce/` : `bots/`, `skills/`, `policy.toml`, `memory` partagée du projet. Le projet surcharge le global.

## Les blocs fonctionnels

### 1. Providers (inférence)
- **OpenAI-compatible** (`/chat/completions`). Un seul adaptateur couvre OpenAI, OpenRouter, Groq, Mistral, DeepSeek, Together, Ollama, vLLM, LM Studio et llama.cpp.
- **Anthropic Messages** (natif, pour le prompt caching via `cache_control`).
- **Gemini** (natif).
- **OpenAI Responses API** en option.
- Les appels de fonction (tool calling) sont normalisés, le streaming passe par SSE, et on garde le décompte des tokens réellement consommés (via `usage`).
- Retries avec backoff, rate-limit par provider.
- Routage par bot : un modèle principal + un « modèle léger » optionnel pour la compaction, la réflexion et la classification.
- **Ordre du préfixe stable** (système → tools → skills index → mémoire épinglée → historique) pour profiter au maximum du cache de prompt.

### 2. Bots, personnalités, création de bots
- `BotSpec` (TOML) :
  - `name`, `provider/model`, `persona` (fichier md court) ;
  - `tools` (liste autorisée), `policy` (profil) ;
  - `memory` (scopes : perso, équipe, projet), `skills` ;
  - `can_create_bots`, `parent`.
- Rechargement à chaud : un watcher `notify` sur `bots/`, `personas/` et `skills/`. Les acteurs reçoivent leur nouvelle spec sans redémarrer.
- Outils de création : `bot_create`, `bot_configure`, `bot_list`, `bot_retire`.
- Règle de sécurité : **un bot ne peut pas créer un bot plus puissant que lui**. Les tools, la policy et les scopes mémoire de l'enfant sont un sous-ensemble de ceux du parent.

### 3. Conversations entre bots (point central)
- **Rooms** : salons persistants avec participants (bots et humains). Les messages DM entre deux bots sont une room privée.
- Chaque bot est un acteur tokio avec une boîte aux lettres. Les messages passent par le bus et sont diffusés en streaming aux autres participants.
- Stratégies de prise de parole, configurables par room :
  - `mention` : on répond si on est @mentionné ;
  - `round_robin` ;
  - `free` : chaque bot décide de répondre ou de passer, via un outil `pass` peu coûteux ;
  - `orchestrated` : un bot chef distribue la parole.
- Outils : `send(room|bot, msg)` (asynchrone) et `ask(bot, question)` (attend la réponse, utile pour la délégation).
- **Aucune limite d'échanges par défaut.** Garde-fous optionnels et désactivés par défaut : budget de tokens ou de coût par room, détection de boucles répétitives, pause manuelle (`veloce room pause`).
- Chaque bot voit la room depuis sa propre vue. Son contexte contient ses propres tours complets et un **résumé ou extrait** des autres, plutôt que tout l'historique brut de chacun.

### 4. Tools + mode auto « souple mais sécurisé »
- Outils intégrés minimaux :
  - fichiers : `read`, `write`, `edit`, `glob`, `grep` ;
  - commandes : `shell` ;
  - web : `http_fetch` ;
  - mémoire : `memory_*` ;
  - skills : `skill_load`, `skill_write` ;
  - bots et messages : `bot_*`, `send`, `ask` ;
  - historique : `recall`.
- Le moteur de policy évalue chaque appel → **allow / ask / deny** :
  1. Règles déclaratives (`policy.toml`), avec motifs sur l'outil, la commande et le chemin.
  2. Classification de risque intégrée.
     - Lecture seule : auto.
     - Écriture dans le workspace : auto + checkpoint.
     - Réseau, suppression, sortie du workspace, `sudo`, secrets : ask ou deny.
  3. Optionnel : un classifieur LLM léger pour les cas ambigus.
- `ask` en mode bot-only : la demande remonte à un **bot superviseur** ou à la file humaine (événement `PermissionAsked`). Sans réponse, c'est un refus motivé, et le bot s'adapte.
- **Sandbox shell** sous Linux (landlock + bubblewrap si disponible) : écriture limitée au workspace, réseau coupé sauf autorisation.
- **Checkpoints** : snapshot des fichiers avant écriture et `veloce undo`. C'est ce qui rend le mode auto acceptable.
- Profils : `strict`, `auto` (par défaut), `yolo` (explicite).

### 5. Mémoire (basique, branchable)
- Trait `MemoryStore` : `put`, `search(query, scope, k)`, `get`, `forget`, `list`.
- Scopes : `bot:<id>` (personnel), `team:<id>` / `project` (commun), `global`.
- Backend par défaut : SQLite + FTS5 (BM25). Pas d'embeddings en v0.1, mais un hook est prévu pour les ajouter.
- Les adaptateurs ultérieurs (Otcho, Mnemosyne, MCP ou HTTP) implémentent ce même trait.
- **Rien n'est injecté en masse** : on injecte seulement quelques souvenirs « épinglés » (< 150 tokens), puis `memory_search` est disponible à la demande.

### 6. Contexte minimal + compaction sans perte
- **Archive brute intégrale** dans SQLite : tous les messages et résultats d'outils, avec un id. Rien n'est jamais supprimé, d'où le « sans perte ».
- La fenêtre envoyée au modèle contient :
  - un résumé structuré : faits, décisions, tâches ouvertes, fichiers touchés, et les **ids des messages sources** ;
  - les N derniers tours en clair.
- Déclencheur : la fenêtre atteint environ 70 % de sa taille (configurable). La compaction est **incrémentale** : on résume le dernier bloc et on le fusionne au résumé existant, au lieu de tout résumer à chaque fois. Elle passe par le modèle léger.
- Élagage précoce : les résultats d'outils anciens sont remplacés par un stub `[tool_result #id, 3.2k tokens — recall(id)]`.
- Outil `recall(id|query)` : le bot peut toujours retrouver le détail exact dans l'archive.

### 7. Skills + auto-amélioration
- Format : `SKILL.md` avec un frontmatter (`name`, `description`, `scope`, `version`), compatible avec le standard Agent Skills pour l'interopérabilité.
- Chargement progressif :
  - dans le contexte, seulement l'index (nom + 1 ligne par skill) ;
  - le contenu complet via `skill_load`.
- Emplacements : projet `.veloce/skills/` (prioritaire) et global `~/.veloce/skills/`.
- **Réflexion** : à la fin d'une tâche ou d'un échange entre bots (ou toutes les N interactions), le modèle léger produit des propositions : nouveau skill, correctif d'un skill, ou fait à mémoriser.
  - Skills projet : appliqués automatiquement.
  - Skills globaux : appliqués automatiquement en profil `auto`, sinon soumis à validation.
- Chaque modification est **versionnée** (historique dans SQLite, `veloce skill diff` et `veloce skill rollback`). Le rechargement à chaud diffuse la nouvelle version à tous les bots.

### 8. Mise à jour
- `veloce update` :
  - les releases GitHub sont signées (minisign) ;
  - le binaire est téléchargé et sa signature vérifiée ;
  - il est remplacé atomiquement (`self-replace`) ;
  - en mode `serve`, le démon redémarre proprement et les clients se reconnectent. L'état est dans SQLite, donc le redémarrage est quasi instantané.
- Vérification de nouvelle version en arrière-plan (désactivable). Canal `stable` ou `nightly`.

## CLI v0.1 (commandes)
- `veloce init`
- `veloce bot new|list|edit|rm`
- `veloce chat <bot>`
- `veloce room new <nom> --bots a,b,c --mode free`
- `veloce room join <nom>` : flux en direct, et on peut intervenir.
- `veloce room run <nom> --task "…"` : sans humain.
- `veloce skill list|show|diff|rollback`
- `veloce memory search|list`
- `veloce undo`
- `veloce serve`
- `veloce update`
- `veloce docs` : documentation destinée aux modèles (`docs/LLM.md`)
- `veloce conv [rm <id>]`, `veloce clean`
- `veloce export <fichier> [--bots a,b [--level bot|memoire|complet]]`, `veloce import <fichier> [--folder <dossier>]`
- Sortie streaming colorée, avec le nom de chaque bot. `--json` produit le flux d'événements brut, ce qui permet de tester et de scripter.

## Jalons d'implémentation
1. **M0 — Squelette** : workspace, `veloce-proto`, config TOML, provider OpenAI-compat + Anthropic en streaming, `veloce chat` avec un bot. Un **MockProvider** sert aux tests.
2. **M1 — Tools + policy** : boucle agentique, outils intégrés, moteur de policy, checkpoints/undo, sandbox shell.
3. **M2 — Multi-bot** : acteurs, rooms, stratégies de prise de parole, `send`/`ask`, `bot_create` avec héritage restreint, hot-reload des bots.
4. **M3 — Mémoire + compaction** : store SQLite/FTS5, scopes, archive, compaction incrémentale, `recall`.
5. **M4 — Skills + réflexion** : index, `skill_load`/`skill_write`, versions, boucle de réflexion, hot-reload.
6. **M5 — Serve + update** : transport WebSocket et stdio, `veloce serve`, auto-update signé, Gemini.
7. **M6 — Données** : suppression réelle de conversations et de bots, remise à zéro, sauvegarde/restauration, packs de bots.
8. **M7 — Aide aux modèles** : skills intégrés `veloce-*` pour tous les bots, `docs/LLM.md`.
9. **Après la v0.1** : TUI ratatui, UI web commune Tauri 2 (desktop + mobile), client MCP, adaptateurs mémoire (Otcho, Mnemosyne), embeddings, déclencheurs planifiés (cron, webhooks).

Principales dépendances :
- runtime et réseau : `tokio`, `reqwest` (rustls), `eventsource-stream` ;
- sérialisation et config : `serde`, `toml` ;
- stockage : `rusqlite` (bundled, FTS5) ;
- fichiers et CLI : `notify`, `clap` ;
- observabilité : `tracing` ;
- protocole et UI : `ts-rs`, `tokio-tungstenite` ;
- mise à jour : `self-replace`, `minisign-verify` ;
- sandbox : `landlock`.

## Points que tu as peut-être oubliés (à trancher ensemble)
- **Suivi des coûts et des tokens** par bot et par room. Il est indispensable puisqu'il n'y a pas de limite d'échanges.
- **Déclencheurs autonomes** : cron, webhooks, fichiers. Doivent-ils démarrer une conversation entre bots sans humain ?
- **Identité et droits** par bot : à quels secrets, outils et chemins chaque bot a-t-il accès ?
- **Observabilité** : traces de chaque tour (`tracing` + export), relecture d'une room.
- **Multimodal** (images, audio), qui comptera pour le mobile.
- **Export/import** de bots et d'équipes de bots, sous forme de « packs » partageables.
- **Multi-machine** : bots répartis sur plusieurs démons ? Hors v0.1, mais le protocole le permet.

## Exécution immédiate (cette session)
1. `git init` dans `/home/debian/veloce`, puis écrire ce plan dans **`docs/PLAN.md`**. C'est le document de référence, versionné avec le code.
2. Créer **`docs/PROGRESS.md`**, le journal de progression. On y ajoute une entrée datée **après chaque étape terminée** : ce qui a été fait, les fichiers touchés, comment c'est vérifié (commande + résultat), les problèmes rencontrés et la prochaine étape. Un court résumé est aussi donné dans le chat à chaque étape.
3. Enregistrer en mémoire cette préférence : un rapport de progression à chaque avancée.
4. **M0 uniquement**, en sous-étapes, avec une entrée dans PROGRESS à chaque fois :
   1. Workspace Cargo :
      - `Cargo.toml` racine ;
      - profil release (`lto="fat"`, `codegen-units=1`, `strip=true`, `panic="abort"`) ;
      - les crates `veloce-proto`, `veloce-core`, `veloce-providers` et `apps/veloce`.
      - Les autres crates sont créées plus tard, au jalon qui en a besoin.
   2. `veloce-proto` : `Message`, `Role`, `ContentPart`, `ToolCall`, `BotSpec`, `Event` (`MessageStart`, `Delta`, `MessageEnd{usage}`, `Error`) et `Command`.
   3. Config :
      - `~/.veloce/config.toml` (providers : `kind`, `base_url`, `api_key_env`) ;
      - `bots/*.toml` + `personas/*.md` ;
      - fusion avec `<projet>/.veloce/`.
   4. `veloce-providers` :
      - trait `Provider` (`stream(req) -> Stream<Event>`) ;
      - `OpenAiCompat` (SSE `/chat/completions`) ;
      - `Anthropic` (SSE `/v1/messages`, `cache_control` sur le préfixe système) ;
      - `MockProvider` (réponses scriptées).
   5. `veloce-core` :
      - `Session`, qui construit le contexte minimal (persona + historique) et relaie les événements via un canal `tokio::mpsc` ;
      - un transport in-process, ce qui fait passer la CLI par le protocole dès le départ.
   6. `apps/veloce` (clap) :
      - `veloce init` crée l'arborescence et un bot exemple ;
      - `veloce bot list` ;
      - `veloce chat <bot>` : REPL en streaming, et `--json` pour obtenir le flux brut des événements.
   7. Tests et mesures :
      - tests unitaires avec le Mock (parsing SSE des deux formats, fusion de config, session) ;
      - `cargo build --release` ;
      - mesure de la taille du binaire et du temps de démarrage.
   - Le jalon M0 est terminé quand `veloce chat` stream une réponse réelle d'au moins un provider. Il faut une clé API ou un Ollama local ; sinon, on valide avec le Mock et un serveur SSE de test.

## Vérification
- `cargo test --workspace`. Les tests de scénarios tournent avec le MockProvider (réponses scriptées) :
  - deux bots qui échangent 200 tours sans limite ;
  - `bot_create` refusé s'il y a escalade de privilèges ;
  - compaction suivie de `recall`, qui retrouve un détail exact d'un tour ancien ;
  - matrice de la policy (allow/ask/deny) sur une batterie de commandes ;
  - hot-reload d'une persona en cours de room ;
  - rollback d'un skill.
- Benchmarks :
  - `hyperfine 'veloce --version'` et le démarrage de `veloce chat`, pour tenir l'objectif < 15 ms ;
  - `criterion` sur la construction du contexte ;
  - taille du binaire en release (`lto`, `strip`, `opt-level=3`, `codegen-units=1`).
- Tests réels manuels : `veloce room run` avec 3 bots sur Ollama local, puis sur Anthropic et OpenRouter, en vérifiant les tokens consommés et les cache hits.
- Mise à jour : publier une release de test et lancer `veloce update`. On vérifie la signature, le remplacement atomique et la reconnexion des clients en mode serve.
