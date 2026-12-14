//! Eternal: gives back the memory of collections that grew for a big world
//! and are now mostly empty.
//!
//! A `HashMap` or `Vec` never shrinks by itself. After a teleport or a
//! render distance change, the per-section and per-column maps stay at
//! their peak size for the rest of the session (tens of MB at render
//! distance 32). [`ShrinkSparse::shrink_sparse`] is called where entries
//! leave (a column unloading), costs two integer compares when nothing is
//! to be done, and only shrinks once the collection is under a sixth full,
//! down to twice its length. That gap means a collection that is shrunk
//! then refills doesn't shrink again until it has emptied again.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, Hash};

/// Smaller collections aren't worth the rehash.
const MIN_CAPACITY: usize = 256;
/// Shrink when capacity is more than this many times the length.
const SLACK: usize = 6;

/// Whether a collection of `len` entries in room for `cap` should shrink.
pub(crate) fn is_sparse(len: usize, cap: usize) -> bool {
    cap >= MIN_CAPACITY && cap / SLACK > len
}

/// The capacity to shrink to.
fn target(len: usize) -> usize {
    len * 2
}

pub(crate) trait ShrinkSparse {
    /// Shrinks if the collection is mostly empty; whether it did.
    fn shrink_sparse(&mut self) -> bool;
}

impl<K: Eq + Hash, V, S: BuildHasher> ShrinkSparse for HashMap<K, V, S> {
    fn shrink_sparse(&mut self) -> bool {
        let sparse = is_sparse(self.len(), self.capacity());
        if sparse {
            self.shrink_to(target(self.len()));
        }
        sparse
    }
}

impl<K: Eq + Hash, S: BuildHasher> ShrinkSparse for HashSet<K, S> {
    fn shrink_sparse(&mut self) -> bool {
        let sparse = is_sparse(self.len(), self.capacity());
        if sparse {
            self.shrink_to(target(self.len()));
        }
        sparse
    }
}

impl<T> ShrinkSparse for Vec<T> {
    fn shrink_sparse(&mut self) -> bool {
        let sparse = is_sparse(self.len(), self.capacity());
        if sparse {
            self.shrink_to(target(self.len()));
        }
        sparse
    }
}

impl<T> ShrinkSparse for VecDeque<T> {
    fn shrink_sparse(&mut self) -> bool {
        let sparse = is_sparse(self.len(), self.capacity());
        if sparse {
            self.shrink_to(target(self.len()));
        }
        sparse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_collections_are_left_alone() {
        let mut map: HashMap<u32, u32> = (0..100).map(|i| (i, i)).collect();
        map.retain(|&k, _| k == 0);
        let cap = map.capacity();
        assert!(!map.shrink_sparse());
        assert_eq!(map.capacity(), cap);
    }

    #[test]
    fn a_mostly_empty_map_shrinks_and_keeps_its_entries() {
        let mut map: HashMap<u32, u32> = (0..100_000).map(|i| (i, i)).collect();
        map.retain(|&k, _| k < 100);
        let before = map.capacity();
        assert!(map.shrink_sparse());
        assert!(map.capacity() < before / 100);
        assert_eq!(map.len(), 100);
        assert!((0..100).all(|k| map.get(&k) == Some(&k)));
    }

    #[test]
    fn hysteresis_stops_a_refilling_map_shrinking_again() {
        let mut map: HashMap<u32, u32> = (0..100_000).map(|i| (i, i)).collect();
        map.retain(|&k, _| k < 5_000);
        assert!(map.shrink_sparse());
        // Right after shrinking and at any fill up to the old size.
        assert!(!map.shrink_sparse());
        for i in 0..5_000 {
            map.remove(&i);
            map.insert(i + 1_000_000, 0);
            assert!(!map.shrink_sparse());
        }
    }

    #[test]
    fn sets_vecs_and_deques_shrink() {
        let mut set: HashSet<u32> = (0..50_000).collect();
        set.retain(|&k| k < 10);
        assert!(set.shrink_sparse() && set.capacity() < 1_000);
        let mut vec: Vec<u32> = Vec::with_capacity(100_000);
        vec.extend(0..10);
        assert!(vec.shrink_sparse() && vec.capacity() < 1_000);
        let mut deque: VecDeque<u32> = VecDeque::with_capacity(100_000);
        deque.extend(0..10);
        assert!(deque.shrink_sparse() && deque.capacity() < 1_000);
    }
}
