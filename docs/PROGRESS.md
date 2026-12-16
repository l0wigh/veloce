# Veloce — journal de progression

Une entrée par étape terminée. Plan de référence : [PLAN.md](PLAN.md).

## 2026-12-16 — Initialisation
- **Fait :** dépôt git, `docs/PLAN.md`, ce journal.
- **Constat :** aucune clé API ni Ollama sur la machine. M0 sera validé avec le provider Mock et un faux serveur SSE local.
- **Suite :** M0.1, workspace Cargo.

> Les entrées M0.1 à M0.7 ont été rédigées ensemble, en fin de jalon, et non après chaque sous-étape.

## 2026-12-16 — M0.1 Workspace Cargo
- **Fait :** crates `veloce-proto`, `veloce-providers`, `veloce-core` et binaire `apps/veloce`. Profil release optimisé.
- **Vérifié :** `cargo build` sans erreur.

## 2026-12-16 — M0.2 Protocole
- **Fait :** `Message`, `ContentPart`, `ToolCall`, `BotSpec`, `Usage`, `Command` (`SendMessage`, `Cancel`), `Event` (`MessageStart`, `Delta`, `MessageEnd`, `Cancelled`, `Error`).
- **Fichier :** `crates/veloce-proto/src/lib.rs`.

## 2026-12-16 — M0.3 Configuration
- **Fait :** config globale + projet (bots, personas), `VELOCE_HOME` pour changer de dossier.
- **Écart au plan (sécurité) :** les providers sont lus **uniquement** dans la config globale, pour qu'un dépôt cloné ne puisse pas rediriger une clé API.
- **Fichier :** `crates/veloce-core/src/config.rs`.
- **Vérifié :** tests de fusion et de persona hors dossier.

## 2026-12-16 — M0.4 Providers
- **Fait :** OpenAI-compatible, Anthropic, Mock. Flux tronqué et erreurs HTTP signalés.
- **Écarts au plan :** le trait renvoie des `Chunk` (le cœur les traduit en `Event`). Cache Anthropic sur le prompt système **et** le dernier message, car un prompt minimal est trop court pour être mis en cache seul.
- **Problème réglé :** `ring` (TLS plus léger) est déprécié faute de post-quantique ; retour à `aws-lc-rs`.
- **Vérifié :** tests contre un faux serveur SSE local.

## 2026-12-16 — M0.5 Session et transport in-process
- **Fait :** `Session` pilotée par `Command`/`Event` via `tokio::mpsc`, interruption d'un tour.
- **Fichier :** `crates/veloce-core/src/session.rs`.
- **Vérifié :** tests d'historique et d'annulation.

## 2026-12-16 — M0.6 CLI
- **Fait :** `veloce init`, `veloce bot list`, `veloce chat <bot>` (`--json`, Ctrl-C). Les caractères de contrôle des réponses sont filtrés.
- **Vérifié :** essai réel avec le bot `echo` (mode texte et JSON).

## 2026-12-16 — M0.7 Tests et mesures
- **Vérifié :** `cargo test` : 8 réussis, 0 échec. `cargo clippy --all-targets -- -D warnings` : propre.

| Mesure (release, cette machine) | Résultat | Objectif |
|---|---|---|
| Taille du binaire | 5,5 Mo | < 15 Mo |
| `--version` (médiane, 50 essais) | 1,2 ms | < 15 ms |
| Un tour complet `chat echo` | 1,7 ms | < 15 ms au démarrage |
| RAM au repos | 3,7 Mo | < 30 Mo |

- **Non vérifié :** aucune réponse réelle d'un modèle (pas de clé ni d'Ollama). Une clé invalide envoyée à Anthropic donne bien un 401. Ctrl-C au clavier n'a pas été essayé à la main.
- **Limites connues :** pas de retries, pas de tool calls, pas de mémoire entre deux lancements (prévus M1 à M3).
- **Suite :** valider avec un vrai provider pour clore M0, puis M1 (tools + policy).

## 2026-12-16 — Premier commit
- **Fait :** commit initial avec le plan, ce journal et le code de M0.
- **Suite :** inchangée (essai avec un vrai provider, puis M1).

## 2026-12-16 — Préparation de l'essai avec OpenCode Go
- **Constat :** OpenCode Go demande un User-Agent propre au client et un identifiant de conversation dans `x-opencode-session`.
- **Fait :** User-Agent `veloce/<version>` sur les requêtes ; option `session_header` pour les providers de type `openai`.
- **Vérifié :** `cargo test` et `cargo clippy` sans erreur ; en-têtes reçus par un faux serveur local, identifiant identique sur deux tours.
- **Non vérifié :** appel réel à OpenCode Go (clé à fournir).
- **Suite :** essai réel pour clore M0, puis M1.

## 2026-12-16 — M0 validé avec un vrai modèle
- **Vérifié :** `veloce chat go` (OpenCode Go, `deepseek-v4.1-flash`), essai lancé par l'utilisateur : réponse reçue, 56 tokens en entrée (0 en cache), 5 en sortie.
- **Suite :** M1 (tools + policy).

> Les entrées M1.1 à M1.4 ont été rédigées ensemble, en fin de jalon.

## 2026-12-16 — M1.1 Appels d'outils dans le protocole et les providers
- **Fait :** `ToolDef`, raisonnement du modèle (renvoyé pendant un tour avec outils), événements `ToolCallRequested`, `PermissionAsked`, `ToolResult`, commande `Permission`. OpenAI-compatible et Anthropic assemblent les appels reçus en fragments.
- **Vérifié :** 6 tests providers.

## 2026-12-16 — M1.2 Policy, checkpoints, sandbox (`veloce-policy`)
- **Fait :** décisions allow / ask / deny, profils `strict`, `auto`, `yolo`, règles `policy.toml`, `veloce undo`, sandbox bubblewrap (dossier personnel caché, secrets masqués, variables d'environnement retirées, réseau coupé sauf validation).
- **Sécurité :** un projet ne peut qu'ajouter des restrictions (règles `allow` ignorées, `yolo` ramené à `auto`).
- **Écarts au plan :** pas de landlock (bubblewrap seul) ; pas de classifieur LLM (optionnel dans le plan). En `auto`, seule une courte liste de commandes de lecture passe sans demander, car `undo` ne couvre pas les écritures du shell.

## 2026-12-16 — M1.3 Outils (`veloce-tools`)
- **Fait :** `read`, `write`, `edit`, `glob`, `grep`, `shell`, `http_fetch`. Aucun outil par défaut : chaque bot les liste dans `tools`.

## 2026-12-16 — M1.4 Boucle agentique et CLI
- **Fait :** boucle modèle → outils → modèle (50 étapes au plus), historique cohérent après interruption, demande `[o/N]` (refus automatique sans terminal), `--profile`, `veloce undo`.
- **Vérifié :** `cargo test` : 16 réussis, 0 échec ; clippy propre ; scénario CLI complet contre un faux serveur (écriture, lecture en sandbox, `rm` refusé, `undo`).
- **Mesures (release) :** binaire 7,3 Mo (< 15 Mo), `--version` sous l'objectif de 15 ms.
- **Non vérifié :** appels d'outils avec un vrai modèle ; saisie `o/N` au clavier ; `cargo` lancé dans le sandbox ; RAM au repos non remesurée.
- **Limites :** `undo` ne couvre pas le shell ; une commande validée a le réseau et peut écrire dans le projet ; les secrets sont reconnus par leur nom ; les checkpoints ne sont pas purgés ; pas de retries.
- **Suite :** essai réel des outils, puis M2 (multi-bot).

## 2026-12-16 — Premier essai réel des outils
- **Vérifié (essai de l'utilisateur, `deepseek-v4.1-flash`) :** `write`, puis deux commandes validées au clavier ; 2693 tokens en entrée (1536 en cache), 360 en sortie.
- **Problèmes :** le modèle s'est présenté comme Claude ; `ls` sur le dossier du projet en chemin absolu demandait une validation.
- **Fait :** le prompt système nomme le modèle ; les chemins absolus situés dans le projet sont admis pour les commandes de lecture.
- **Vérifié :** `cargo test` et clippy sans erreur ; correction non réessayée avec le vrai modèle.
- **Suite :** M2 (multi-bot).

> Les entrées M2.1 à M2.3 ont été rédigées ensemble, en fin de jalon.

## 2026-12-16 — M2.1 Agent réutilisable
- **Fait :** la boucle d'un bot passe de `session.rs` à `agent.rs`, partagée par les sessions et les salons.

## 2026-12-16 — M2.2 Outils entre bots (`team.rs`)
- **Fait :** `ask`, `send`, `pass`, `bot_create`, `bot_list`, `bot_retire` ; rechargement à chaud.
- **Sécurité :** un enfant n'a jamais plus d'outils ni de droits que son parent ; un bot sollicité par `ask` est limité à ceux du demandeur, et ses demandes de permission sont refusées ; 3 niveaux de `ask` au plus.

## 2026-12-16 — M2.3 Salons
- **Fait :** modes `mention`, `round_robin`, `free`, `orchestrated` ; `veloce room new|run|join` ; `--max-turns` (désactivé par défaut) ; Ctrl-C met en pause.
- **Vérifié :** `cargo test` : 25 réussis (dont 200 tours sans limite, escalade refusée, persona rechargée) ; clippy propre ; CLI essayée avec le provider mock. Binaire : 7,4 Mo.
- **Écarts au plan :** un seul orateur à la fois au lieu d'un acteur tokio par bot ; rechargement par relecture avant chaque tour au lieu d'un watcher `notify` ; `ask` ouvre une conversation neuve ; pas de `bot_configure`, de `veloce bot new|edit|rm`, de bot superviseur, de budget ni de détection de boucles.
- **Limites :** l'historique d'un salon n'est pas conservé entre deux lancements (M3) ; un bot peut en influencer un autre plus puissant par ses messages dans un salon ; chaque bot reçoit les messages des autres en entier (résumés prévus en M3).
- **Non vérifié :** salon avec un vrai modèle ; intervention au clavier pendant un tour.
- **Suite :** essai réel, puis M3 (mémoire + compaction).

## 2026-12-16 — Premier salon réel
- **Vérifié (essai de l'utilisateur) :** deux bots `deepseek-v4.1-flash` échangent ; intervention au clavier prise en compte.
- **Problème :** les bots écrivaient « pass » en texte au lieu d'appeler l'outil, ce qui les relançait jusqu'à `--max-turns`.
- **Fait :** un « pass » écrit compte comme un passage ; consigne du salon précisée ; l'outil `ask` liste les bots disponibles.
- **Vérifié :** `cargo test` et clippy sans erreur ; correction non réessayée avec le vrai modèle.
- **Priorité précisée par l'utilisateur :** l'usage principal est `veloce chat` avec un bot qui en consulte d'autres au besoin ; les salons sont un plus.

## 2026-12-16 — Consultation entre bots validée
- **Vérifié (essai de l'utilisateur) :** dans `veloce chat go`, le bot lit le projet, consulte `critique` par `ask`, puis répond en tenant compte de la critique : 5079 tokens en entrée (2816 en cache), 1769 en sortie.
- **Suite :** commit de M2, puis M3 (mémoire + compaction).

> Les entrées M3.1 à M3.3 ont été rédigées ensemble, en fin de jalon.

## 2026-12-16 — M3.1 Stockage (`veloce-memory`)
- **Fait :** SQLite (WAL, FTS5) dans `~/.veloce/veloce.db` (droits 600) : archive des messages, résumés, souvenirs ; trait `MemoryStore`.

## 2026-12-16 — M3.2 Contexte (`context.rs`)
- **Fait :** conversation reprise par bot et par dossier (`--new` pour repartir) ; élagage des gros résultats d'outils anciens ; compaction incrémentale à 70 % de `context_window` (64 000 par défaut), avec `light_model` optionnel ; outil `recall`.

## 2026-12-16 — M3.3 Mémoire des bots
- **Fait :** `memory_save`, `memory_search`, `memory_forget` (activés par `"memory"` dans `tools`), portées `me`, `project`, `global`, souvenirs épinglés (600 caractères au plus) ; `veloce memory list|search|forget`.
- **Sécurité :** écrire un souvenir `global` demande une validation ; `recall` est limité à sa propre conversation.
- **Vérifié :** `cargo test` : 31 réussis, 0 échec ; clippy propre ; reprise et `--new` essayés avec le provider mock.
- **Mesures (release) :** binaire 9,7 Mo (< 15 Mo), démarrage de `chat` 8,7 ms avec la base (< 15 ms).
- **Écarts au plan :** pas de crates `veloce-store` ni `veloce-context` (un module suffit) ; pas de portée `team:` ; taille du contexte estimée à 4 octets par token.
- **Limites :** la transcription d'un salon n'est pas rejouée (chaque bot garde sa vue) ; deux sessions simultanées du même bot dans le même dossier mélangent leur conversation ; la qualité des résumés n'est pas vérifiée.
- **Non vérifié :** mémoire et compaction avec un vrai modèle.
- **Suite :** essai réel, puis M4 (skills + réflexion).

## 2026-12-16 — Conversations indépendantes du dossier
- **Demande de l'utilisateur :** l'objectif est un système avec GUI ; les conversations ne doivent pas être fixées sur un dossier.
- **Fait :** conversations avec numéro, bot, titre et dossier facultatif ; `Conversation` et `Envelope` dans le protocole (`--json` porte le numéro) ; `veloce conv`, `chat --conv N|--new|--no-folder` ; une conversation ne s'ouvre qu'une fois (verrou) ; migration des conversations de M3.
- **Sans dossier :** pas d’outils de fichiers ni de shell (`http_fetch`, `ask` et `memory` restent) ; pas de souvenirs `project`.
- **Vérifié :** `cargo test` : 34 réussis, 0 échec ; clippy propre ; commandes essayées avec le provider mock sur une base à l'ancien format.
- **Reste à faire :** `veloce serve` (M5) pour que plusieurs fenêtres partagent une conversation.

## 2026-12-16 — Délégation d'un lead vers d'autres bots
- **Demande de l'utilisateur :** piloter depuis un lead dev des bots qui travaillent régulièrement dans le même dossier.
- **Fait :** `chat --folder` et `room --folder` ; un bot sollicité travaille dans le dossier de la conversation, garde la mémoire des demandes précédentes, montre ses appels d'outils (événement `Delegated`) et transmet ses demandes de permission à l'humain ; `veloce undo` annule le tour entier, délégations comprises. Remplace le refus automatique prévu en M2.
- **Inchangé :** un bot sollicité n'a jamais plus d'outils ni un profil plus libre que le demandeur.
- **Vérifié :** `cargo test` : 35 réussis, 0 échec ; clippy propre.
- **Non vérifié :** délégation avec un vrai modèle.
- **Limites :** les bots travaillent l'un après l'autre, pas en parallèle ; une délégation interrompue n'est pas gardée en mémoire par le bot sollicité (ses fichiers restent).

## 2026-12-16 — Délégation validée avec un vrai modèle
- **Vérifié (essai de l'utilisateur, `lead` et `dev`, `deepseek-v4.1-flash`) :** `lead` délègue, `dev` écrit `tri.py` et ses tests dans le dossier donné, `lead` relit et relance les tests ; 24150 tokens en entrée (15104 en cache), 3711 en sortie.
- **Constat :** six demandes d'autorisation pour cette petite tâche, surtout des commandes enchaînées commençant par `cd <dossier> &&`.
- **Suite :** décider d'un niveau d'autonomie pour le shell, commit de M3, puis M4.

> Les entrées M4.1 et M4.2 ont été rédigées ensemble, en fin de jalon.

## 2026-12-16 — M4.1 Skills
- **Fait :** `SKILL.md` (global `~/.veloce/skills`, projet `<dossier>/.veloce/skills`, prioritaire) ; index d'une ligne par skill dans le prompt ; outils `skill_load` et `skill_write` (activés par `"skills"`) ; versions dans la base ; `veloce skill list|show|diff|rollback` ; rechargement au tour suivant.
- **Sécurité :** ni lecture ni écriture à travers un lien symbolique ; `strict` demande une validation.

## 2026-12-16 — M4.2 Réflexion
- **Fait :** tous les `reflect_every` messages (10 par défaut, 0 pour désactiver), le `light_model` relit les derniers échanges, sans les résultats d'outils, et peut appeler `skill_write` ou `memory_save` sous la même policy. Active pour tout bot ayant `skills` ou `memory`.
- **Vérifié :** `cargo test` : 38 réussis, 0 échec ; clippy propre.
- **Écarts au plan :** un module dans `veloce-core` au lieu d'une crate ; réflexion au fil des messages seulement, pas de détection de fin de tâche ni à la fin d'un salon.
- **Limites :** en `auto`, un skill global s'applique sans validation (comme prévu au plan) et guide alors tous les bots ; les bots sollicités par `ask` comptent leurs propres messages ; pas de `veloce skill rm` (supprimer le dossier à la main).
- **Non vérifié :** skills et réflexion avec un vrai modèle.
- **Suite :** essai réel, puis M5 (serve + update).

> Les entrées M5.1 à M5.3 ont été rédigées ensemble, en fin de jalon.

## 2026-12-16 — M5.1 Provider Gemini
- **Fait :** `kind = "gemini"` : streaming, appels d'outils, signatures de raisonnement renvoyées.
- **Non vérifié :** aucun appel réel. La doc consultée ne couvre qu'en partie le format `generateContent` (retour des résultats d'outils, signatures) ; testé contre un faux serveur seulement.

## 2026-12-16 — M5.2 `veloce serve`
- **Fait :** `hub.rs` (conversations partagées), JSON-RPC sur WebSocket et stdio ; protocole décrit dans [PROTOCOL.md](PROTOCOL.md).
- **Sécurité :** écoute locale par défaut, jeton de 256 bits (droits 600), messages limités à 1 Mo.
- **Vérifié :** faux jeton refusé ; deux clients sur la même conversation.

## 2026-12-16 — M5.3 `veloce update`
- **Fait :** binaire signé minisign, version et cible dans le commentaire signé (pas de retour en arrière), remplacement sur place ; `--check`.
- **Vérifié :** `cargo test` : 42 réussis, 0 échec ; clippy propre ; binaire 10,3 Mo.
- **Non vérifié :** remplacement réel du binaire (aucune release publiée).
- **Écarts au plan :** pas de vérification en arrière-plan, pas de canal `nightly`, pas de redémarrage automatique de `serve`.
- **Reste pour la v0.1 :** retries et limites de débit des providers ; `bot new|edit|rm` et `bot_configure` ; landlock ; dépôt de releases et clé de signature.

## 2026-12-16 — Compléments v0.1
- **Fait :** nouvelles tentatives (429 et 5xx, 4 essais, `retry-after`) et `requests_per_minute` par provider ; `veloce bot new|edit|rm` et outil `bot_configure` ; repli landlock quand bubblewrap manque ; `scripts/release.sh` (construit et signe, ne publie rien).
- **Corrigé :** avec `VELOCE_HOME` défini, `~/.veloce` était pris pour la config d'un projet.
- **Vérifié :** `cargo test` : 45 réussis, 0 échec ; clippy propre ; binaire 10,4 Mo ; commandes `bot` essayées.
- **Non vérifié :** `requests_per_minute` (pas de test) ; `scripts/release.sh` (minisign et clé à fournir).
- **Reste :** publier une première version (adresse et clé à choisir) ; essais réels d'Anthropic, Gemini, `serve` avec une interface et `update`.

## 2026-12-16 — M6 : suppression, clean, export
- **Fait :** `veloce conv rm` ; `veloce bot rm` avec ou sans les données (et retrait des salons) ; `veloce clean` ; `veloce export` / `import` (sauvegarde complète ou pack de bots avec `--bots`) ; `conversation.delete` et `bot.delete` dans `serve`, notification `closed`.
- **Choix :** effacement réel (`secure_delete`, `VACUUM`, journal tronqué) ; restauration seulement sur une installation sans conversation ni souvenir ; un pack n'apporte ni config ni policy, et ses bots perdent `yolo` et la création de bots.
- **Vérifié :** `cargo test` (dont absence du texte effacé dans les fichiers de la base, aller-retour export → clean → import, pack piégé) ; clippy propre ; commandes essayées dans un `VELOCE_HOME` temporaire.
- **Limites :** la sauvegarde n'est pas chiffrée ; les `.veloce/` de projet ne sont ni exportés ni effacés ; un import de fichiers interrompu en cours de route (disque plein) reste partiel.
- **Non vérifié :** suppression depuis un vrai client WebSocket ; restauration sur une autre machine.

## 2026-12-16 — M6 : niveaux de pack
- **Fait :** `export --bots … --level bot|memoire|complet` ; import d'un pack dans une installation en service, conversations et messages renumérotés ; `import --folder`.
- **Choix :** le dossier d'origine des conversations d'un pack n'est jamais repris ; les souvenirs sont affichés avant confirmation ; un bot déjà présent est ignoré avec ses données.
- **Limites :** `complet` n'emporte pas ce qu'un bot a retenu en étant sollicité dans les conversations d'autres bots, ni dans les salons.

## 2026-12-16 — M7 : skills intégrés et documentation pour modèles
- **Fait :** `veloce-basics`, `veloce-team`, `veloce-memory`, embarqués, indexés dans le prompt de tous les bots ; `skill_load` toujours fourni ; `docs/LLM.md` et `veloce docs`.
- **Choix :** noms `veloce-*` réservés ; sans l'outil `skills`, un bot ne lit que les intégrés.
- **Corrigé :** un nouveau test tournait sans fin (deux bots mock en mode `free` sans plafond) et épuisait la mémoire ; le salon est plafonné à un tour.
- **Vérifié :** 56 tests (un échoue si une commande ou un outil n'est pas documenté), clippy propre, `skill list|show|rollback` et `docs` dans un `VELOCE_HOME` temporaire.
- **Limites :** un modèle sans support des outils reçoit désormais `skill_load` et peut refuser la requête.
- **Non vérifié :** l'effet des skills sur un vrai modèle.

## 2026-12-16 — Dossier par défaut et profil `smart`
- **Fait :** sans dossier, une conversation travaille dans `default_folder` (`~/veloce-work`) et garde ses outils ; `veloce conv folder`, `conversation.set_folder` ; profil `smart` avec juge (`judge_model` par bot), événement `judged`.
- **Choix :** le juge autorise ou renvoie à l'humain, ne refuse jamais ; règles `ask`, écritures git/`.veloce` et arguments de plus de 16 ko ne lui sont pas soumis ; un bot de projet ou d'un pack ne peut pas être `smart`.
- **Vérifié :** `cargo test`, clippy propre ; TUI contre un faux modèle : juge qui autorise et qui hésite, dossier par défaut, `/cd`.
- **Limites :** la qualité des verdicts dépend du modèle choisi et n'a pas été éprouvée ; un juge peut être trompé par les arguments qu'il lit ; les avis ne sont pas conservés dans l'historique.
- **Non vérifié :** un vrai modèle juge.
- **Ensuite :** `smart` est devenu le profil par défaut (bots sans `policy`, `bot new`, `init`) ; bots de projet et de pack restent en `auto`. Skill intégré `veloce-docs` (la doc complète, sans shell) ; `veloce-basics` corrigé pour le dossier par défaut.
