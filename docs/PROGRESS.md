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
