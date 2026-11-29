//! At most one warning per window for each kind of thing that keeps
//! happening: an outage answers every request and fails every background
//! pass, so one warning per window, with how many it stood for, reaches an
//! operator without flooding the log. Per process, on its monotonic clock.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often one kind is warned of.
pub const WARN_EVERY: Duration = Duration::from_secs(10);

/// When each kind was last warned of, and how many times it happened since
/// without a warning.
#[derive(Debug)]
pub struct Warnings<K> {
    last: Mutex<HashMap<K, (Instant, u64)>>,
}

impl<K> Default for Warnings<K> {
    fn default() -> Self {
        Self {
            last: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Hash + Eq> Warnings<K> {
    /// Whether to warn of `kind` happening at `now`: `Some(n)` with the `n`
    /// times since the last warning that were not warned of, once
    /// [`WARN_EVERY`] has passed (or the first time); `None` otherwise,
    /// counting this one for the next warning.
    pub fn admit(&self, kind: K, now: Instant) -> Option<u64> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        match last.get_mut(&kind) {
            Some((at, skipped)) if now.duration_since(*at) < WARN_EVERY => {
                *skipped += 1;
                None
            }
            Some((at, skipped)) => {
                let since = std::mem::take(skipped);
                *at = now;
                Some(since)
            }
            None => {
                last.insert(kind, (now, 0));
                Some(0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One warning per kind per window, carrying how many it stood for;
    /// each kind has its own window.
    #[test]
    fn a_kind_warns_once_per_window_with_what_it_skipped() {
        let warnings = Warnings::default();
        let t0 = Instant::now();
        assert_eq!(warnings.admit("a", t0), Some(0));
        assert_eq!(warnings.admit("a", t0 + Duration::from_secs(1)), None);
        assert_eq!(warnings.admit("a", t0 + Duration::from_secs(9)), None);
        assert_eq!(warnings.admit("b", t0 + Duration::from_secs(9)), Some(0));
        assert_eq!(warnings.admit("a", t0 + WARN_EVERY), Some(2));
        assert_eq!(warnings.admit("a", t0 + WARN_EVERY), None);
    }
}
