//! Last subscription quotas really reported by providers.
//!
//! This cache contains no credential and no account information. A provider
//! records a complete set of windows after a real reading; readers never turn
//! a missing reading into a zero percent.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use veloce_proto::{QuotaProviderKind, QuotaStatus, QuotaWindow, QuotaWindowKind};

#[derive(Clone, Debug, Default)]
pub struct QuotaCache {
    values: Arc<Mutex<BTreeMap<String, QuotaStatus>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl QuotaCache {
    /// Merges the windows just reported into the last reading of `provider`.
    /// An empty set is not a reading and leaves the previous value untouched.
    pub fn record(&self, provider: &str, kind: QuotaProviderKind, windows: Vec<QuotaWindow>) {
        if windows.is_empty() {
            return;
        }
        let mut values = lock(&self.values);
        let status = values
            .entry(provider.to_owned())
            .or_insert_with(|| QuotaStatus {
                provider: provider.to_owned(),
                kind,
                windows: Vec::new(),
                updated_at: None,
            });
        if status.kind != kind {
            status.windows.clear();
            status.kind = kind;
        }
        for window in windows {
            match status
                .windows
                .iter_mut()
                .find(|old| old.kind == window.kind)
            {
                Some(old) => *old = window,
                None => status.windows.push(window),
            }
        }
        status.windows.sort_by_key(|window| match window.kind {
            QuotaWindowKind::FiveHour => 0,
            QuotaWindowKind::Weekly => 1,
            QuotaWindowKind::Monthly => 2,
        });
        status.updated_at = Some(now());
    }

    /// The last reading for this provider and kind, if one succeeded. A window
    /// that has reset since is left out: its percentage says nothing any more.
    pub fn get(&self, provider: &str, kind: QuotaProviderKind) -> Option<QuotaStatus> {
        lock(&self.values)
            .get(provider)
            .filter(|status| status.kind == kind)
            .cloned()
            .map(|mut status| {
                let now = now();
                status
                    .windows
                    .retain(|w| w.resets_at.is_none_or(|at| at > now));
                status
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veloce_proto::QuotaWindowKind;

    const LATER: i64 = 4_000_000_000;

    #[test]
    fn a_window_that_has_reset_is_no_longer_reported() {
        let cache = QuotaCache::default();
        let window = |kind, resets_at| QuotaWindow {
            kind,
            used_percent: 95.0,
            resets_at,
        };
        cache.record(
            "cc",
            QuotaProviderKind::ClaudeCode,
            vec![
                window(QuotaWindowKind::FiveHour, Some(now() - 1)),
                window(QuotaWindowKind::Weekly, Some(LATER)),
                window(QuotaWindowKind::Monthly, None),
            ],
        );
        let kinds: Vec<_> = cache
            .get("cc", QuotaProviderKind::ClaudeCode)
            .unwrap()
            .windows
            .iter()
            .map(|w| w.kind)
            .collect();
        assert_eq!(kinds, [QuotaWindowKind::Weekly, QuotaWindowKind::Monthly]);
    }

    #[test]
    fn a_missing_reading_is_not_zero_and_a_kind_change_does_not_reuse_it() {
        let cache = QuotaCache::default();
        assert_eq!(cache.get("cc", QuotaProviderKind::ClaudeCode), None);
        cache.record(
            "cc",
            QuotaProviderKind::ClaudeCode,
            vec![QuotaWindow {
                kind: QuotaWindowKind::FiveHour,
                used_percent: 0.0,
                resets_at: Some(LATER),
            }],
        );
        let got = cache.get("cc", QuotaProviderKind::ClaudeCode).unwrap();
        assert_eq!(got.windows[0].used_percent, 0.0);
        assert!(got.updated_at.is_some());
        assert_eq!(cache.get("cc", QuotaProviderKind::OpencodeGo), None);

        cache.record("cc", QuotaProviderKind::ClaudeCode, Vec::new());
        assert_eq!(
            cache
                .get("cc", QuotaProviderKind::ClaudeCode)
                .unwrap()
                .windows,
            got.windows
        );

        cache.record(
            "cc",
            QuotaProviderKind::ClaudeCode,
            vec![QuotaWindow {
                kind: QuotaWindowKind::Weekly,
                used_percent: 15.0,
                resets_at: Some(LATER),
            }],
        );
        let merged = cache.get("cc", QuotaProviderKind::ClaudeCode).unwrap();
        assert_eq!(merged.windows.len(), 2);
        assert_eq!(merged.windows[0].kind, QuotaWindowKind::FiveHour);
        assert_eq!(merged.windows[0].used_percent, 0.0);
        assert_eq!(merged.windows[1].kind, QuotaWindowKind::Weekly);
        assert_eq!(merged.windows[1].used_percent, 15.0);
    }
}
