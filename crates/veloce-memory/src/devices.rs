//! Paired browsers: one secret per device, only its hash is kept.
//!
//! A pairing is a long secret (link and QR code) and a short code (typed by
//! hand), single use. The command line and the server share the database, so
//! every check and its consumption happen in one write transaction.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use veloce_proto::Device;

use crate::sqlite::text;
use crate::{Result, Store};

/// Tables of this module, created with the others.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS devices(
    -- Never reused: a number stands for one device in notices and connections.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE,
    created INTEGER NOT NULL,
    last_seen INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS pairings(
    secret_hash BLOB PRIMARY KEY,
    code_hash BLOB NOT NULL UNIQUE,
    expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS pairing_guard(
    id INTEGER PRIMARY KEY CHECK (id = 1),
    failures INTEGER NOT NULL,
    locked_until INTEGER NOT NULL);
";

/// Without 0, 1, I and O, which are mistaken for one another. 32 symbols, so
/// that a random byte picks one without bias.
const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 8;
/// Bytes of a secret or a token, written in hexadecimal.
const SECRET_BYTES: usize = 32;
const MAX_FAILURES: i64 = 5;
const LOCK_SECONDS: i64 = 15 * 60;
/// A device unused for this long expires.
const EXPIRY_SECONDS: i64 = 90 * 24 * 3600;
/// `last_seen` is not rewritten more often than this.
const SEEN_SECONDS: i64 = 5 * 60;
const MAX_NAME: usize = 64;

/// A pairing just created: what to show to the person adding a device.
#[derive(Debug, Clone)]
pub struct NewPairing {
    /// Long secret, carried by the link and the QR code.
    pub secret: String,
    /// Short code to type, such as `K7QM-4XHD`.
    pub code: String,
    /// Unix time in seconds.
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// Unknown, used or expired secret or code.
    Invalid,
    /// Too many wrong codes: try again later.
    Locked,
    Store(String),
}

fn store_error(e: rusqlite::Error) -> PairError {
    PairError::Store(text(e))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| format!("random generator unavailable: {e}"))?;
    Ok(bytes)
}

fn secret() -> Result<String> {
    Ok(random::<SECRET_BYTES>()?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn hash(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

/// What was typed, without dashes nor spaces and in capitals, if it has the
/// length of a code.
fn as_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .take(CODE_LENGTH + 1)
        .collect();
    (code.chars().count() == CODE_LENGTH).then_some(code)
}

/// The name comes from a browser and is shown in terminals and pages: neither
/// control characters nor those that reorder or hide text.
fn sanitize(name: &str) -> String {
    let visible: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
                    '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
        })
        .collect();
    let spaced = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = spaced.chars().take(MAX_NAME).collect();
    capped.trim_end().to_owned()
}

const COLUMNS: &str = "id, name, created, last_seen";

fn device(row: &Row) -> rusqlite::Result<Device> {
    Ok(Device {
        id: row.get(0)?,
        name: row.get(1)?,
        created_at: row.get(2)?,
        last_seen_at: row.get(3)?,
        current: false,
    })
}

fn purge_pairings(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM pairings WHERE expires <= ?1", [now])
        .map(drop)
}

fn purge_devices(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM devices WHERE last_seen <= ?1",
        [now - EXPIRY_SECONDS],
    )
    .map(drop)
}

/// Takes the write lock at once: what is read cannot change before the commit,
/// even from another process.
fn write(db: &Connection) -> rusqlite::Result<Transaction<'_>> {
    Transaction::new_unchecked(db, TransactionBehavior::Immediate)
}

impl Store {
    /// A single-use secret and code, valid for `ttl`.
    pub fn create_pairing(&self, ttl: Duration) -> Result<NewPairing> {
        self.create_pairing_by(None, ttl)
    }

    /// The same, asked by a paired device: refused if it has been revoked, in
    /// the same transaction, so that it cannot leave itself a way back.
    pub fn create_pairing_by(&self, device: Option<i64>, ttl: Duration) -> Result<NewPairing> {
        let secret = secret()?;
        let code: String = random::<CODE_LENGTH>()?
            .iter()
            .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
            .collect();
        let now = now();
        let ttl = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
        let expires_at = now.saturating_add(ttl);
        let db = self.lock();
        let tx = write(&db).map_err(text)?;
        purge_pairings(&tx, now).map_err(text)?;
        if let Some(id) = device {
            let known = tx
                .query_row("SELECT 1 FROM devices WHERE id = ?1", [id], |_| Ok(()))
                .optional()
                .map_err(text)?;
            if known.is_none() {
                return Err(veloce_i18n::t!("devices.not_found", id = id));
            }
        }
        tx.execute(
            "INSERT INTO pairings(secret_hash, code_hash, expires) VALUES (?1, ?2, ?3)",
            params![hash(&secret), hash(&code), expires_at],
        )
        .map_err(text)?;
        tx.commit().map_err(text)?;
        Ok(NewPairing {
            secret,
            code: format!("{}-{}", &code[..4], &code[4..]),
            expires_at,
        })
    }

    /// Consumes a secret or a code; returns the new device and its token.
    ///
    /// Only wrong codes are counted, and only codes are blocked: a secret is
    /// too long to be guessed, so a stranger can never keep the link or the QR
    /// code from working.
    pub fn redeem_pairing(
        &self,
        secret_or_code: &str,
        name: &str,
    ) -> std::result::Result<(String, Device), PairError> {
        let token = secret().map_err(PairError::Store)?;
        let code = as_code(secret_or_code);
        let (column, value) = match &code {
            Some(code) => ("code_hash", code.as_str()),
            None => ("secret_hash", secret_or_code.trim()),
        };
        let now = now();
        let db = self.lock();
        let tx = write(&db).map_err(store_error)?;
        purge_pairings(&tx, now).map_err(store_error)?;
        let (failures, locked_until): (i64, i64) = tx
            .query_row(
                "SELECT failures, locked_until FROM pairing_guard WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(store_error)?
            .unwrap_or_default();
        if code.is_some() && now < locked_until {
            return Err(PairError::Locked);
        }
        let consumed = tx
            .execute(
                &format!("DELETE FROM pairings WHERE {column} = ?1"),
                [hash(value)],
            )
            .map_err(store_error)?;
        if consumed == 0 {
            if code.is_some() {
                // The count starts over once the lock is set.
                let (failures, locked_until) = if failures + 1 >= MAX_FAILURES {
                    (0, now + LOCK_SECONDS)
                } else {
                    (failures + 1, locked_until)
                };
                tx.execute(
                    "INSERT OR REPLACE INTO pairing_guard(id, failures, locked_until)
                     VALUES (1, ?1, ?2)",
                    [failures, locked_until],
                )
                .map_err(store_error)?;
            }
            tx.commit().map_err(store_error)?;
            return Err(PairError::Invalid);
        }
        tx.execute("DELETE FROM pairing_guard", [])
            .map_err(store_error)?;
        let mut name = sanitize(name);
        if name.is_empty() {
            name = veloce_i18n::t!("devices.default_name");
        }
        let added = tx
            .query_row(
                &format!(
                    "INSERT INTO devices(name, token_hash, created, last_seen)
                     VALUES (?1, ?2, ?3, ?3) RETURNING {COLUMNS}"
                ),
                params![name, hash(&token), now],
                device,
            )
            .map_err(store_error)?;
        tx.commit().map_err(store_error)?;
        Ok((token, added))
    }

    /// The device holding this token, if not revoked nor expired.
    pub fn authenticate_device(&self, token: &str) -> Result<Option<Device>> {
        let now = now();
        let db = self.lock();
        let found = db
            .query_row(
                &format!("SELECT {COLUMNS} FROM devices WHERE token_hash = ?1 AND last_seen > ?2"),
                params![hash(token), now - EXPIRY_SECONDS],
                device,
            )
            .optional()
            .map_err(text)?;
        let Some(mut found) = found else {
            return Ok(None);
        };
        if now - found.last_seen_at >= SEEN_SECONDS {
            db.execute(
                "UPDATE devices SET last_seen = ?1 WHERE id = ?2",
                [now, found.id],
            )
            .map_err(text)?;
            found.last_seen_at = now;
        }
        Ok(Some(found))
    }

    /// Paired devices, oldest first; `current` is left to the caller.
    pub fn devices(&self) -> Result<Vec<Device>> {
        let db = self.lock();
        purge_devices(&db, now()).map_err(text)?;
        let mut statement = db
            .prepare(&format!("SELECT {COLUMNS} FROM devices ORDER BY id"))
            .map_err(text)?;
        let rows = statement.query_map([], device).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    pub fn rename_device(&self, id: i64, name: &str) -> Result<Device> {
        let name = sanitize(name);
        if name.is_empty() {
            return Err(veloce_i18n::t!("devices.empty_name"));
        }
        let db = self.lock();
        purge_devices(&db, now()).map_err(text)?;
        db.query_row(
            &format!("UPDATE devices SET name = ?1 WHERE id = ?2 RETURNING {COLUMNS}"),
            params![name, id],
            device,
        )
        .optional()
        .map_err(text)?
        .ok_or_else(|| veloce_i18n::t!("devices.not_found", id = id))
    }

    /// `false` if there was no such device. Pending pairings are dropped too:
    /// the revoked device may have created one to come back.
    pub fn revoke_device(&self, id: i64) -> Result<bool> {
        let db = self.lock();
        let tx = write(&db).map_err(text)?;
        let removed = tx
            .execute("DELETE FROM devices WHERE id = ?1", [id])
            .map_err(text)?
            > 0;
        if removed {
            tx.execute("DELETE FROM pairings", []).map_err(text)?;
        }
        tx.commit().map_err(text)?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier};

    use super::*;

    const TTL: Duration = Duration::from_secs(300);

    fn path(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("veloce-devices-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("veloce.db")
    }

    fn store(test: &str) -> Store {
        Store::open(&path(test)).unwrap()
    }

    fn sql(store: &Store, sql: &str) {
        store.lock().execute_batch(sql).unwrap();
    }

    fn count(store: &Store, table: &str) -> i64 {
        store
            .lock()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn invalid(store: &Store, typed: &str) {
        assert_eq!(
            store.redeem_pairing(typed, "x").unwrap_err(),
            PairError::Invalid
        );
    }

    #[test]
    fn a_pairing_serves_once_and_nothing_is_kept_in_clear() {
        let store = store("once");
        let pairing = store.create_pairing(TTL).unwrap();
        assert_eq!(pairing.secret.len(), 64);
        assert_eq!(pairing.code.len(), 9);
        assert_eq!(&pairing.code[4..5], "-");
        assert!(
            pairing
                .code
                .bytes()
                .all(|b| b == b'-' || ALPHABET.contains(&b))
        );
        let (token, added) = store.redeem_pairing(&pairing.secret, "Phone").unwrap();
        assert_eq!(added.name, "Phone");
        assert!(!added.current);
        // Neither half of the pairing works again.
        invalid(&store, &pairing.secret);
        invalid(&store, &pairing.code);
        let kept: Vec<u8> = store
            .lock()
            .query_row("SELECT token_hash FROM devices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, hash(&token));
        assert_eq!(store.authenticate_device(&token).unwrap(), Some(added));
        assert_eq!(store.authenticate_device("").unwrap(), None);
        assert_eq!(store.authenticate_device(&pairing.secret).unwrap(), None);
    }

    #[test]
    fn a_code_is_matched_without_case_nor_dash() {
        let store = store("case");
        let pairing = store.create_pairing(TTL).unwrap();
        let typed = format!(" {} ", pairing.code.replace('-', "").to_lowercase());
        store.redeem_pairing(&typed, "a").unwrap();
    }

    #[test]
    fn an_expired_pairing_is_refused_and_purged() {
        let store = store("expired");
        let pairing = store.create_pairing(Duration::ZERO).unwrap();
        invalid(&store, &pairing.secret);
        assert_eq!(count(&store, "pairings"), 0);
    }

    #[test]
    fn wrong_codes_lock_codes_but_never_the_link() {
        let path = path("lock");
        let store = Store::open(&path).unwrap();
        let pairing = store.create_pairing(TTL).unwrap();
        // Neither a wrong secret nor what cannot be a code is counted.
        for _ in 0..20 {
            invalid(&store, &"0".repeat(64));
            invalid(&store, "nope");
        }
        for _ in 0..5 {
            invalid(&store, "0000-0000");
        }
        // Persisted: another process sees it, and the right code waits too.
        let other = Store::open(&path).unwrap();
        assert_eq!(
            other.redeem_pairing(&pairing.code, "a").unwrap_err(),
            PairError::Locked
        );
        other.redeem_pairing(&pairing.secret, "a").unwrap();
        // A successful pairing lifts the lock.
        let next = other.create_pairing(TTL).unwrap();
        other.redeem_pairing(&next.code, "b").unwrap();
    }

    #[test]
    fn the_lock_ends() {
        let store = store("unlock");
        let pairing = store.create_pairing(TTL).unwrap();
        for _ in 0..5 {
            invalid(&store, "0000-0000");
        }
        sql(
            &store,
            "UPDATE pairing_guard SET locked_until = unixepoch()",
        );
        invalid(&store, "0000-0000");
        store.redeem_pairing(&pairing.code, "a").unwrap();
    }

    #[test]
    fn only_one_of_simultaneous_redemptions_wins() {
        let path = path("race");
        let first = Store::open(&path).unwrap();
        for by_code in [false, true] {
            let pairing = first.create_pairing(TTL).unwrap();
            let typed = if by_code {
                pairing.code
            } else {
                pairing.secret
            };
            let barrier = Arc::new(Barrier::new(4));
            // One connection each, as the command line and the server have.
            let threads: Vec<_> = (0..4)
                .map(|_| {
                    let store = Store::open(&path).unwrap();
                    let (barrier, typed) = (barrier.clone(), typed.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        store.redeem_pairing(&typed, "a")
                    })
                })
                .collect();
            let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
            assert!(
                results
                    .iter()
                    .all(|r| matches!(r, Ok(_) | Err(PairError::Invalid)))
            );
        }
        assert_eq!(first.devices().unwrap().len(), 2);
    }

    #[test]
    fn last_seen_is_written_from_time_to_time_and_old_devices_expire() {
        let store = store("seen");
        let pairing = store.create_pairing(TTL).unwrap();
        let (token, _) = store.redeem_pairing(&pairing.secret, "a").unwrap();
        let seen = |ago: i64| {
            sql(
                &store,
                &format!("UPDATE devices SET last_seen = unixepoch() - {ago}"),
            );
            store.authenticate_device(&token).unwrap()
        };
        let recent = seen(60).unwrap();
        assert!(now() - recent.last_seen_at >= 60, "not rewritten");
        let older = seen(3600).unwrap();
        assert!(now() - older.last_seen_at < 60);
        assert_eq!(store.devices().unwrap()[0], older);
        assert!(seen(EXPIRY_SECONDS - 60).is_some());
        assert!(seen(EXPIRY_SECONDS + 1).is_none());
        assert!(store.devices().unwrap().is_empty());
    }

    #[test]
    fn a_revoked_device_cannot_create_a_pairing() {
        let store = store("by-revoked");
        let pairing = store.create_pairing(TTL).unwrap();
        let (_, added) = store.redeem_pairing(&pairing.secret, "a").unwrap();
        assert!(store.create_pairing_by(Some(added.id), TTL).is_ok());
        store.revoke_device(added.id).unwrap();
        assert!(store.create_pairing_by(Some(added.id), TTL).is_err());
        assert_eq!(count(&store, "pairings"), 0);
    }

    #[test]
    fn rename_and_revoke() {
        let store = store("revoke");
        let pairing = store.create_pairing(TTL).unwrap();
        let (token, added) = store.redeem_pairing(&pairing.secret, "  ").unwrap();
        assert!(!added.name.is_empty());
        let renamed = store
            .rename_device(added.id, " My\n\u{202e}phone\u{7}  ")
            .unwrap();
        assert_eq!(renamed.name, "My phone");
        let long = store.rename_device(added.id, &"é".repeat(200)).unwrap();
        assert_eq!(long.name.chars().count(), MAX_NAME);
        assert!(store.rename_device(added.id, "\u{200b}").is_err());
        assert!(store.rename_device(added.id + 1, "x").is_err());

        let pending = store.create_pairing(TTL).unwrap();
        assert!(store.revoke_device(added.id).unwrap());
        assert!(!store.revoke_device(added.id).unwrap());
        assert_eq!(store.authenticate_device(&token).unwrap(), None);
        invalid(&store, &pending.secret);
        // A number is never given twice.
        let pairing = store.create_pairing(TTL).unwrap();
        let (_, next) = store.redeem_pairing(&pairing.secret, "b").unwrap();
        assert!(next.id > added.id);
    }

    #[test]
    fn an_export_has_no_device_and_clean_erases_them() {
        let store = store("clean");
        let pairing = store.create_pairing(TTL).unwrap();
        let (token, _) = store
            .redeem_pairing(&pairing.secret, "very-private-name")
            .unwrap();
        store.create_pairing(TTL).unwrap();
        for _ in 0..5 {
            invalid(&store, "0000-0000");
        }
        let dump = serde_json::to_string(&store.dump().unwrap()).unwrap();
        assert!(!dump.contains("very-private-name"));
        assert!(store.is_empty().unwrap(), "devices do not block a restore");
        store.wipe().unwrap();
        for table in ["devices", "pairings", "pairing_guard"] {
            assert_eq!(count(&store, table), 0, "{table}");
        }
        assert_eq!(store.authenticate_device(&token).unwrap(), None);
    }
}
