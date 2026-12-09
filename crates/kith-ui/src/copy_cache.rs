//! Per-thread cache for translated UI copy, keyed by message id.
//!
//! Views call `t(key)` on every frame. Formatting through Fluent each time costs a lock on the
//! locale plus an allocation per string, so `i18n::t` keeps the results here. A global generation
//! counter, bumped whenever the UI language changes, invalidates every thread's cache without
//! taking a lock on the hot path.
#![cfg_attr(not(feature = "gpui"), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Incremented on every UI language change.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Marks every cached translation stale. Call after the new locale is stored.
pub(crate) fn invalidate() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Current generation. Read it before the locale so a concurrent change can only make the stored
/// entry look stale, never hide a newer locale behind an old generation.
pub(crate) fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Translations for one generation. Cloning `V` should be cheap (`SharedString` is an `Arc<str>`).
pub(crate) struct CopyCache<V> {
    generation: u64,
    entries: HashMap<String, V>,
}

impl<V: Clone> CopyCache<V> {
    pub(crate) fn new() -> Self {
        Self { generation: 0, entries: HashMap::new() }
    }

    /// Returns the cached value for `key`, or computes it with `make` and stores it.
    /// Entries from an older generation are dropped first.
    pub(crate) fn get_or_insert_with(&mut self, generation: u64, key: &str, make: impl FnOnce() -> V) -> V {
        if self.generation != generation {
            self.entries.clear();
            self.generation = generation;
        }
        if let Some(value) = self.entries.get(key) {
            return value.clone();
        }
        let value = make();
        self.entries.insert(key.to_owned(), value.clone());
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn computes_once_per_key_and_generation() {
        let mut cache = CopyCache::new();
        let calls = Cell::new(0);
        let make = |text: &'static str| {
            calls.set(calls.get() + 1);
            text.to_owned()
        };
        assert_eq!(cache.get_or_insert_with(0, "chat-send", || make("Send")), "Send");
        assert_eq!(cache.get_or_insert_with(0, "chat-send", || make("unused")), "Send");
        assert_eq!(calls.get(), 1);

        // A new generation (language switch) recomputes.
        assert_eq!(cache.get_or_insert_with(1, "chat-send", || make("发送")), "发送");
        assert_eq!(cache.get_or_insert_with(1, "chat-send", || make("unused")), "发送");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn invalidate_advances_the_generation() {
        let before = generation();
        invalidate();
        assert!(generation() > before);
    }
}
