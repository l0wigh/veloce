//! Optional spending limits, per turn, per day and per room, and the tool steps of a turn.
//! Kept in a file of their own: older versions refuse a `config.toml` with
//! fields they do not know.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use veloce_memory::Store;

/// In the global folder, which no file tool may touch.
pub const FILE: &str = "spending.json";

/// Tool steps of a turn when none are set: a guard against a bot going in circles.
pub const DEFAULT_STEPS: u32 = 200;
pub const MAX_SET_STEPS: u32 = 1000;

/// Millionths of a dollar; `None` is no limit, 0 allows no billed call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub turn_microusd: Option<u64>,
    pub day_microusd: Option<u64>,
    /// A ceiling per room; `None` is no ceiling per room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_microusd: Option<BTreeMap<String, u64>>,
    /// 1 to `MAX_SET_STEPS`; absent, `DEFAULT_STEPS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
}

/// An amount in dollars; `None` if it is negative, not a number, or absurd.
pub fn microusd(dollars: f64) -> Option<u64> {
    if !(0.0..=1e12).contains(&dollars) {
        return None;
    }
    let micro = (dollars * 1e6).round() as u64;
    // A tiny amount must not become the limit that allows nothing.
    Some(if dollars > 0.0 { micro.max(1) } else { 0 })
}

impl Limits {
    /// No file is no limit; one that cannot be read is an error, never that.
    pub fn load(global: &Path) -> Result<Self, String> {
        let path = global.join(FILE);
        let fail = |error: &dyn std::fmt::Display| {
            veloce_i18n::t!(
                "core.limits.unreadable",
                path = path.display(),
                error = error
            )
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let limits: Self = serde_json::from_slice(&bytes).map_err(|e| fail(&e))?;
                match limits.max_steps {
                    Some(n) if !(1..=MAX_SET_STEPS).contains(&n) => {
                        Err(fail(&format_args!("max_steps: {n}")))
                    }
                    _ => Ok(limits),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(fail(&e)),
        }
    }

    /// Replaces the file at once: a reader sees the old limits or the new ones.
    pub fn save(&self, global: &Path) -> std::io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let temporary = global.join(format!("{FILE}.{}-{number}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(&temporary).and_then(|mut file| {
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            std::fs::rename(&temporary, global.join(FILE))
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }
}

/// Tool steps a turn may take. An unreadable file gives the default: it only
/// stops what is billed, which `reached` sees to.
pub(crate) fn steps(global: &Path) -> u32 {
    let set = Limits::load(global)
        .ok()
        .and_then(|limits| limits.max_steps);
    set.unwrap_or(DEFAULT_STEPS)
}

fn dollars(microusd: u64) -> String {
    format!("{:.4}", microusd as f64 / 1e6)
}

/// Why no billed model call may start now, for a turn that spent `turn`,
/// in the room `room` when the turn has one.
pub(crate) fn reached(
    global: &Path,
    store: &Store,
    turn: u64,
    room: Option<&str>,
) -> Option<String> {
    let limits = match Limits::load(global) {
        Ok(limits) => limits,
        Err(message) => return Some(message),
    };
    if let Some(max) = limits.turn_microusd.filter(|max| turn >= *max) {
        return Some(veloce_i18n::t!(
            "core.limits.turn",
            spent = dollars(turn),
            limit = dollars(max)
        ));
    }
    if let Some(max) = limits.day_microusd {
        match store.today() {
            Ok(today) if today.spent_microusd >= max => {
                return Some(veloce_i18n::t!(
                    "core.limits.day",
                    spent = dollars(today.spent_microusd),
                    limit = dollars(max),
                    date = today.date,
                    zone = today.zone
                ));
            }
            Ok(_) => {}
            Err(e) => return Some(veloce_i18n::t!("core.limits.unknown_total", error = e)),
        }
    }
    let (room, max) = room.and_then(|name| {
        limits
            .room_microusd
            .as_ref()?
            .get(name)
            .map(|max| (name, *max))
    })?;
    match store.spent_in_room(room) {
        Ok(spent) if spent >= max => Some(veloce_i18n::t!(
            "core.limits.room",
            room = room,
            spent = dollars(spent),
            limit = dollars(max)
        )),
        Ok(_) => None,
        Err(e) => Some(veloce_i18n::t!("core.limits.unknown_total", error = e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_is_not_an_amount() {
        for refused in [-1.0, -1e-9, f64::NAN, f64::INFINITY, 1e13] {
            assert_eq!(microusd(refused), None, "{refused}");
        }
        assert_eq!(microusd(0.0), Some(0));
        assert_eq!(microusd(1e-9), Some(1));
        assert_eq!(microusd(2.5), Some(2_500_000));
    }

    #[test]
    fn an_unreadable_file_is_never_no_limit() {
        let home = std::env::temp_dir().join(format!("veloce-limits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(Limits::load(&home), Ok(Limits::default()));
        let limits = Limits {
            turn_microusd: Some(5),
            day_microusd: None,
            room_microusd: None,
            max_steps: None,
        };
        limits.save(&home).unwrap();
        assert_eq!(Limits::load(&home), Ok(limits.clone()));
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1);
        for bad in [
            "",
            "{",
            r#"{"turn_microusd":-1}"#,
            r#"{"turn_microusd":1.5}"#,
            r#"{"turn":1}"#,
            r#"{"max_steps":0}"#,
            r#"{"max_steps":1001}"#,
            r#"{"max_steps":2.5}"#,
            r#"{"room_microusd":5}"#,
            r#"{"room_microusd":{"r":-1}}"#,
        ] {
            std::fs::write(home.join(FILE), bad).unwrap();
            assert!(Limits::load(&home).is_err(), "{bad}");
            assert_eq!(steps(&home), DEFAULT_STEPS, "{bad}");
        }
        // Written before the steps and the room ceilings could be set.
        let old = r#"{"turn_microusd":5,"day_microusd":null}"#;
        std::fs::write(home.join(FILE), old).unwrap();
        assert_eq!(Limits::load(&home), Ok(limits.clone()));
        assert_eq!(steps(&home), DEFAULT_STEPS);
        for set in [1, MAX_SET_STEPS] {
            let limits = Limits {
                max_steps: Some(set),
                ..limits.clone()
            };
            limits.save(&home).unwrap();
            assert_eq!(steps(&home), set);
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_room_ceiling_refuses_its_billed_calls() {
        let home = std::env::temp_dir().join(format!("veloce-limits-room-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let store = Store::open(&home.join("veloce.db")).unwrap();
        let limits = Limits {
            room_microusd: Some(BTreeMap::from([("kitchen".to_owned(), 10)])),
            ..Limits::default()
        };
        limits.save(&home).unwrap();
        let row = |room: Option<&str>, cost| veloce_memory::UsageRow {
            room: room.map(str::to_owned),
            cost_microusd: cost,
            ..veloce_memory::UsageRow::default()
        };
        store.record_usage(&row(Some("kitchen"), Some(4))).unwrap();
        // An unpriced call is not counted, as with the other limits.
        store.record_usage(&row(Some("kitchen"), None)).unwrap();
        store.record_usage(&row(Some("other"), Some(100))).unwrap();
        assert_eq!(reached(&home, &store, 0, Some("kitchen")), None);
        // No ceiling for that room, or no room at all: no refusal.
        assert_eq!(reached(&home, &store, 0, Some("other")), None);
        assert_eq!(reached(&home, &store, 0, None), None);
        store.record_usage(&row(Some("kitchen"), Some(6))).unwrap();
        let message = reached(&home, &store, 0, Some("kitchen")).unwrap();
        assert!(message.contains("kitchen"), "{message}");
        assert_eq!(reached(&home, &store, 0, Some("other")), None);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
