//! Eternal: a quick hasher for the light engine's section and block keys.
//!
//! The engine looks up a section map for every block light spreads to, and
//! a chunk load touches each section and its 26 neighbours in several maps,
//! about a thousand lookups a column. With std's SipHash those lookups were
//! most of a column's light time. The keys are small coordinates the
//! engine makes itself, so a multiply-and-rotate hash (the scheme rustc's
//! own maps use, written here) spreads them well. Nothing the engine
//! computes depends on a map's order: std's maps already iterate in a
//! different random order each run.

use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<FastHasher>>;
pub(crate) type Set<K> = std::collections::HashSet<K, BuildHasherDefault<FastHasher>>;

const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

pub(crate) struct FastHasher {
    hash: u64,
    /// Tests only: hash with std's SipHash instead, to light a world the
    /// way the engine did before and compare.
    #[cfg(test)]
    sip: Option<std::collections::hash_map::DefaultHasher>,
}

// Derivable only outside tests, where `sip` doesn't exist.
#[allow(clippy::derivable_impls)]
impl Default for FastHasher {
    fn default() -> Self {
        Self {
            hash: 0,
            #[cfg(test)]
            sip: tests::USE_SIP
                .with(|sip| sip.get())
                .then(std::collections::hash_map::DefaultHasher::new),
        }
    }
}

impl FastHasher {
    fn add(&mut self, word: u64) {
        #[cfg(test)]
        if let Some(sip) = &mut self.sip {
            sip.write_u64(word);
            return;
        }
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(SEED);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_i32(&mut self, i: i32) {
        self.add(i as u32 as u64);
    }

    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    fn finish(&self) -> u64 {
        #[cfg(test)]
        if let Some(sip) = &self.sip {
            return sip.finish();
        }
        self.hash
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    thread_local! {
        /// Maps made on this thread while set hash as std's do.
        pub(crate) static USE_SIP: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `f` with the light engine's maps hashing as before.
    pub(crate) fn with_std_hashing<T>(f: impl FnOnce() -> T) -> T {
        USE_SIP.with(|sip| sip.set(true));
        let out = f();
        USE_SIP.with(|sip| sip.set(false));
        out
    }
}
