//! Suppression réelle, remise à zéro, sauvegarde et restauration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use veloce_proto::Message;

use crate::Result;
use crate::sqlite::{Lock, Store, chat_key, searchable, text};

/// Contenu de la base, tel qu'exporté. Les numéros sont conservés : les
/// résumés et `recall` les citent.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dump {
    pub conversations: Vec<(i64, String, Option<String>, String, i64)>,
    pub messages: Vec<(i64, String, String, i64, i64)>,
    pub summaries: Vec<(String, String, i64)>,
    pub memories: Vec<(i64, String, String, bool, i64)>,
    /// (id, chemin, auteur, contenu, date)
    pub skill_versions: Vec<(i64, String, String, String, i64)>,
}

/// Remplace chaque `#<ancien>` cité dans un résumé par le nouveau numéro.
fn renumber(summary: &str, ids: &BTreeMap<i64, i64>) -> String {
    let mut parts = summary.split('#');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        out.push('#');
        match part[..digits].parse::<i64>().ok().and_then(|n| ids.get(&n)) {
            Some(new) => out.push_str(&format!("{new}{}", &part[digits..])),
            None => out.push_str(part),
        }
    }
    out
}

/// Bots dont une clé d'archive porte la mémoire : le titulaire (sauf pour une
/// conversation, connue par sa table) puis les bots sollicités.
fn participants(key: &str) -> Vec<&str> {
    let tail = if key.starts_with("chat#") {
        key.split_once('/').map_or("", |(_, rest)| rest)
    } else {
        // `room:<salon>:<dossier>:<bot>/…` : le dossier peut contenir `/` et `:`.
        key.rsplit_once(':').map_or("", |(_, rest)| rest)
    };
    tail.split('/').filter(|p| !p.is_empty()).collect()
}

/// Clé verrouillée par la session qui écrit sous `key`.
fn root(key: &str) -> &str {
    if key.starts_with("chat#") {
        return key.split('/').next().unwrap_or(key);
    }
    match key.rsplit_once(':') {
        Some((head, tail)) => &key[..head.len() + 1 + tail.find('/').unwrap_or(tail.len())],
        None => key,
    }
}

fn keys(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db
        .prepare("SELECT conv FROM messages UNION SELECT conv FROM summaries")
        .map_err(text)?;
    let rows = statement.query_map([], |r| r.get(0)).map_err(text)?;
    rows.collect::<rusqlite::Result<_>>().map_err(text)
}

fn drop_key(db: &Connection, key: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE conv = ?1)",
        [key],
    )?;
    db.execute("DELETE FROM messages WHERE conv = ?1", [key])?;
    db.execute("DELETE FROM summaries WHERE conv = ?1", [key])?;
    Ok(())
}

/// Sans cela, le texte supprimé resterait lisible dans le fichier.
fn erase(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO messages_fts(messages_fts) VALUES ('optimize');
         INSERT INTO memories_fts(memories_fts) VALUES ('optimize');
         VACUUM;",
    )
    .map_err(text)?;
    let busy: i64 = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(text)?;
    if busy != 0 {
        return Err("données supprimées, mais la base est utilisée ailleurs : \
                    des traces restent dans son journal"
            .into());
    }
    Ok(())
}

fn all<T>(
    db: &Connection,
    sql: &str,
    row: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(sql).map_err(text)?;
    let rows = statement.query_map([], row).map_err(text)?;
    rows.collect::<rusqlite::Result<_>>().map_err(text)
}

impl Store {
    /// Réserve toutes les conversations connues : échoue si l'une est ouverte.
    pub fn claim_all(&self) -> Result<Vec<Lock>> {
        let entries = match std::fs::read_dir(&self.locks) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        entries
            .map(|entry| {
                let path = entry.map_err(|e| e.to_string())?.path();
                let file = File::open(path).map_err(|e| e.to_string())?;
                file.try_lock().map_err(|_| {
                    "une conversation est ouverte : fermer `veloce chat` et `serve`".to_owned()
                })?;
                Ok(Lock(file))
            })
            .collect()
    }

    /// Efface une conversation et la mémoire des bots qu'elle a sollicités.
    pub fn delete_conversation(&self, id: i64) -> Result<()> {
        if self.conversation(id)?.is_none() {
            return Err(format!("conversation {id} introuvable"));
        }
        let key = chat_key(id);
        let _lock = self.claim(&key)?;
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        for other in keys(&tx)? {
            if root(&other) == key {
                drop_key(&tx, &other).map_err(text)?;
            }
        }
        tx.execute("DELETE FROM conversations WHERE id = ?1", [id])
            .map_err(text)?;
        tx.commit().map_err(text)?;
        erase(&db)
    }

    /// Change le dossier d'une conversation fermée ; `None` pour le défaut.
    pub fn set_folder(&self, id: i64, folder: Option<&str>) -> Result<()> {
        let _lock = self.claim(&chat_key(id))?;
        let changed = self
            .lock()
            .execute(
                "UPDATE conversations SET folder = ?1 WHERE id = ?2",
                rusqlite::params![folder, id],
            )
            .map_err(text)?;
        if changed == 0 {
            return Err(format!("conversation {id} introuvable"));
        }
        Ok(())
    }

    /// Conversations du bot, et celles où il a été sollicité.
    pub fn conversations_involving(&self, bot: &str) -> Result<BTreeSet<i64>> {
        let mut ids: BTreeSet<i64> = self
            .conversations()?
            .into_iter()
            .filter(|c| c.bot == bot)
            .map(|c| c.id)
            .collect();
        for key in keys(&self.lock())? {
            if participants(&key).contains(&bot) {
                let id = root(&key).strip_prefix("chat#");
                ids.extend(id.and_then(|id| id.parse::<i64>().ok()));
            }
        }
        Ok(ids)
    }

    /// Efface les conversations et souvenirs d'un bot, y compris ce qu'il a
    /// retenu quand d'autres l'ont sollicité.
    pub fn delete_bot_data(&self, bot: &str) -> Result<()> {
        let own: Vec<i64> = self
            .conversations()?
            .into_iter()
            .filter(|c| c.bot == bot)
            .map(|c| c.id)
            .collect();
        let own_keys: BTreeSet<String> = own.iter().map(|id| chat_key(*id)).collect();
        let all_keys = keys(&self.lock())?;
        let doomed: Vec<&String> = all_keys
            .iter()
            .filter(|k| own_keys.contains(root(k)) || participants(k).contains(&bot))
            .collect();
        let _locks: Vec<Lock> = doomed
            .iter()
            .map(|k| root(k))
            .chain(own_keys.iter().map(String::as_str))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|k| self.claim(k))
            .collect::<Result<_>>()?;

        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        for key in doomed {
            drop_key(&tx, key).map_err(text)?;
        }
        for id in own {
            tx.execute("DELETE FROM conversations WHERE id = ?1", [id])
                .map_err(text)?;
        }
        let scope = format!("bot:{bot}");
        tx.execute(
            "DELETE FROM memories_fts WHERE rowid IN (SELECT id FROM memories WHERE scope = ?1)",
            [&scope],
        )
        .map_err(text)?;
        tx.execute("DELETE FROM memories WHERE scope = ?1", [&scope])
            .map_err(text)?;
        tx.commit().map_err(text)?;
        erase(&db)
    }

    /// Vide la base. L'appelant tient les verrous de `claim_all`.
    pub fn wipe(&self) -> Result<()> {
        let db = self.lock();
        db.execute_batch(
            "BEGIN;
             DELETE FROM conversations; DELETE FROM messages; DELETE FROM messages_fts;
             DELETE FROM summaries; DELETE FROM memories; DELETE FROM memories_fts;
             DELETE FROM skill_versions;
             COMMIT;",
        )
        .map_err(text)?;
        erase(&db)
    }

    pub fn dump(&self) -> Result<Dump> {
        let db = self.lock();
        // Un seul instantané, même si une conversation écrit pendant l'export.
        let tx = db.unchecked_transaction().map_err(text)?;
        Ok(Dump {
            conversations: all(
                &tx,
                "SELECT id, bot, folder, title, updated FROM conversations ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            messages: all(
                &tx,
                "SELECT id, conv, body, active, created FROM messages ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            summaries: all(&tx, "SELECT conv, text, upto FROM summaries", |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?,
            memories: all(
                &tx,
                "SELECT id, scope, text, pinned, created FROM memories ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
            skill_versions: all(
                &tx,
                "SELECT id, path, author, content, created FROM skill_versions ORDER BY id",
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?,
        })
    }

    /// Aucune conversation ni aucun souvenir.
    pub fn is_empty(&self) -> Result<bool> {
        self.lock()
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM conversations)
                 AND NOT EXISTS(SELECT 1 FROM messages) AND NOT EXISTS(SELECT 1 FROM memories)",
                [],
                |r| r.get(0),
            )
            .map_err(text)
    }

    /// Ajoute à une base en service en renumérotant tout ; un souvenir déjà
    /// présent n'est pas doublé. En une seule transaction.
    pub fn merge(&self, dump: &Dump) -> Result<()> {
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        let mut keys = BTreeMap::new();
        for (old, bot, folder, title, updated) in &dump.conversations {
            tx.execute(
                "INSERT INTO conversations(bot, folder, title, updated) VALUES (?1, ?2, ?3, ?4)",
                params![bot, folder, title, updated],
            )
            .map_err(text)?;
            keys.insert(chat_key(*old), chat_key(tx.last_insert_rowid()));
        }
        let moved = |key: &str| {
            let new = keys
                .get(root(key))
                .ok_or_else(|| format!("clé sans conversation : {key:?}"))?;
            Ok::<_, String>(format!("{new}{}", &key[root(key).len()..]))
        };
        let mut ids = BTreeMap::new();
        let mut messages: Vec<_> = dump.messages.iter().collect();
        messages.sort_by_key(|m| m.0);
        for (old, key, body, active, created) in messages {
            let message: Message = serde_json::from_str(body).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO messages(conv, body, active, created) VALUES (?1, ?2, ?3, ?4)",
                params![moved(key)?, body, active, created],
            )
            .map_err(text)?;
            let new = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO messages_fts(rowid, text) VALUES (?1, ?2)",
                params![new, searchable(&message)],
            )
            .map_err(text)?;
            ids.insert(*old, new);
        }
        for (key, summary, upto) in &dump.summaries {
            let upto = ids.range(..=*upto).next_back().map_or(0, |(_, new)| *new);
            tx.execute(
                "INSERT INTO summaries(conv, text, upto) VALUES (?1, ?2, ?3)",
                params![moved(key)?, renumber(summary, &ids), upto],
            )
            .map_err(text)?;
        }
        for (_, scope, memory, pinned, created) in &dump.memories {
            let added = tx
                .execute(
                    "INSERT INTO memories(scope, text, pinned, created)
                     SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS
                     (SELECT 1 FROM memories WHERE scope = ?1 AND text = ?2)",
                    params![scope, memory, pinned, created],
                )
                .map_err(text)?;
            if added == 1 {
                tx.execute(
                    "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
                    params![tx.last_insert_rowid(), memory],
                )
                .map_err(text)?;
            }
        }
        tx.commit().map_err(text)
    }

    /// Restaure dans une base vide, en une seule transaction.
    pub fn restore(&self, dump: &Dump) -> Result<()> {
        if !self.is_empty()? {
            return Err("la base n'est pas vide : lancer `veloce clean` d'abord".into());
        }
        let db = self.lock();
        let tx = db.unchecked_transaction().map_err(text)?;
        tx.execute("DELETE FROM skill_versions", []).map_err(text)?;
        for c in &dump.conversations {
            tx.execute(
                "INSERT INTO conversations(id, bot, folder, title, updated)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![c.0, c.1, c.2, c.3, c.4],
            )
            .map_err(text)?;
        }
        for m in &dump.messages {
            let message: Message = serde_json::from_str(&m.2).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO messages(id, conv, body, active, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![m.0, m.1, m.2, m.3, m.4],
            )
            .map_err(text)?;
            tx.execute(
                "INSERT INTO messages_fts(rowid, text) VALUES (?1, ?2)",
                params![m.0, searchable(&message)],
            )
            .map_err(text)?;
        }
        for s in &dump.summaries {
            tx.execute(
                "INSERT INTO summaries(conv, text, upto) VALUES (?1, ?2, ?3)",
                params![s.0, s.1, s.2],
            )
            .map_err(text)?;
        }
        for m in &dump.memories {
            tx.execute(
                "INSERT INTO memories(id, scope, text, pinned, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![m.0, m.1, m.2, m.3, m.4],
            )
            .map_err(text)?;
            tx.execute(
                "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
                params![m.0, m.2],
            )
            .map_err(text)?;
        }
        for v in &dump.skill_versions {
            tx.execute(
                "INSERT INTO skill_versions(id, path, author, content, created)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![v.0, v.1, v.2, v.3, v.4],
            )
            .map_err(text)?;
        }
        tx.commit().map_err(text)
    }
}
