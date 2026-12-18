// Eternal: a byte-budgeted LRU for decoded sound effects.
//
// The worker decodes a sound to PCM the first time it plays and keeps the
// OpenAL buffer. Nothing ever dropped them, so a long session that touched
// many sounds (music discs, ambient loops, every mob) held all of them. The
// cache evicts the least recently used past a budget, and never one a source
// still plays: those are the entries somebody else holds a handle to.

use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

/// Decoded PCM kept, in bytes, before the least recently used goes. Eternal:
/// 16 MB holds every effect a normal scene plays (a second of 16-bit mono
/// is 88 KB); a sound evicted and played again is decoded on the sound
/// thread, never the frame's.
pub const BUDGET_BYTES: usize = 16 << 20;

struct Entry<V> {
    value: Rc<V>,
    bytes: usize,
    used: u64,
}

pub struct PcmCache<K, V> {
    entries: HashMap<K, Entry<V>>,
    total: usize,
    clock: u64,
    budget: usize,
}

impl<K: Hash + Eq + Clone, V> PcmCache<K, V> {
    pub fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total: 0,
            clock: 0,
            budget,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total = 0;
    }

    pub fn get(&mut self, key: &K) -> Option<Rc<V>> {
        self.clock += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.clock;
        Some(Rc::clone(&entry.value))
    }

    /// Stores `value` of `bytes`, then evicts the least recently used
    /// entries nothing else holds until the cache fits its budget. A sound
    /// that is playing (its `Rc` is held elsewhere) stays, so the cache may
    /// run over the budget while many play at once.
    pub fn insert(&mut self, key: K, value: Rc<V>, bytes: usize) {
        self.clock += 1;
        if let Some(old) = self.entries.insert(
            key.clone(),
            Entry {
                value,
                bytes,
                used: self.clock,
            },
        ) {
            self.total -= old.bytes;
        }
        self.total += bytes;
        while self.total > self.budget {
            let victim = self
                .entries
                .iter()
                .filter(|(k, e)| **k != key && Rc::strong_count(&e.value) == 1)
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone());
            let Some(victim) = victim else { break };
            if let Some(entry) = self.entries.remove(&victim) {
                self.total -= entry.bytes;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_over_budget() {
        let mut cache = PcmCache::new(100);
        cache.insert("a", Rc::new(1), 40);
        cache.insert("b", Rc::new(2), 40);
        assert!(cache.get(&"a").is_some());
        cache.insert("c", Rc::new(3), 40);
        assert!(cache.get(&"b").is_none());
        assert!(cache.get(&"a").is_some());
        assert!(cache.get(&"c").is_some());
        assert_eq!(cache.total, 80);
    }

    #[test]
    fn never_evicts_a_buffer_in_use() {
        let mut cache = PcmCache::new(100);
        let playing = Rc::new(1);
        cache.insert("a", Rc::clone(&playing), 60);
        cache.insert("b", Rc::new(2), 60);
        // "a" is the oldest but plays; "b" is the newest. Over budget, both
        // stay.
        assert_eq!(cache.len(), 2);
        drop(playing);
        cache.insert("c", Rc::new(3), 10);
        assert!(cache.get(&"a").is_none());
        assert!(cache.get(&"b").is_some());
    }

    #[test]
    fn replacing_a_key_keeps_the_total_right() {
        let mut cache = PcmCache::new(100);
        cache.insert("a", Rc::new(1), 30);
        cache.insert("a", Rc::new(2), 50);
        assert_eq!(cache.total, 50);
        cache.clear();
        assert_eq!(cache.total, 0);
    }
}
