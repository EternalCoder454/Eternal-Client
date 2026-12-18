//! Eternal: distant terrain's sections on disk, many to a file. A file
//! holds one level's sections in a square 16 sections across (all heights),
//! each compressed on its own ([`super::section::encode`]); it's read whole
//! into a small cache and written back whole, atomically, once it changed.
//! A file per section, as Pomme kept them, cost a filesystem block or more
//! per section and hundreds of thousands of files once terrain was
//! generated; Voxy and Distant Horizons keep theirs in one database each.
//!
//! A file: `PDTR`, a `u32` version, a `u32` count, then per section its
//! packed key (`u64`), its length (`u32`) and its bytes; little-endian.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use super::section::SectionKey;

/// Sections a file spans on x and z, as a shift.
const REGION_SHIFT: i32 = 4;
/// Files held in memory, least recently used dropped first.
const CACHE_SIZE: usize = 64;
/// Eternal: and at most this many bytes of sections. A region keeps every
/// section ever stored in it, so flying on filled the 64 with ~75 MB that
/// only grew; one dropped is read back from its file when needed.
const CACHE_BYTES: usize = 16 << 20;
const MAGIC: &[u8; 4] = b"PDTR";
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct RegionKey {
    level: u8,
    x: i32,
    z: i32,
}

impl RegionKey {
    fn of(key: SectionKey) -> Self {
        Self {
            level: key.level,
            x: key.x >> REGION_SHIFT,
            z: key.z >> REGION_SHIFT,
        }
    }
}

/// One file's sections, by packed key.
#[derive(Default)]
struct Region {
    sections: HashMap<u64, Box<[u8]>>,
    /// Files whose sections it took over, removed once it's written.
    retire: Vec<PathBuf>,
}

impl Region {
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes;
        let mut take = |n: usize| -> Option<&[u8]> {
            let (head, tail) = rest.split_at_checked(n)?;
            rest = tail;
            Some(head)
        };
        if take(4)? != MAGIC {
            return None;
        }
        if u32::from_le_bytes(take(4)?.try_into().ok()?) != VERSION {
            return None;
        }
        let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
        // Eternal: each section takes at least 12 bytes, so a damaged count
        // can't reserve more than the file could hold.
        let mut sections = HashMap::with_capacity((count as usize).min(bytes.len() / 12));
        for _ in 0..count {
            let key = u64::from_le_bytes(take(8)?.try_into().ok()?);
            let len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
            sections.insert(key, take(len)?.into());
        }
        Some(Self {
            sections,
            retire: Vec::new(),
        })
    }

    /// Eternal: the bytes its sections hold.
    fn size(&self) -> usize {
        self.sections.values().map(|bytes| bytes.len()).sum()
    }

    fn write(&self) -> Vec<u8> {
        let size: usize = self.sections.values().map(|bytes| 12 + bytes.len()).sum();
        let mut out = Vec::with_capacity(12 + size);
        out.extend(MAGIC);
        out.extend(VERSION.to_le_bytes());
        out.extend((self.sections.len() as u32).to_le_bytes());
        // In key order, so a file's bytes follow from what it holds.
        let mut keys: Vec<_> = self.sections.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let bytes = &self.sections[&key];
            out.extend(key.to_le_bytes());
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(bytes.iter());
        }
        out
    }
}

/// A dimension's region files: those in use cached, changes written by
/// [`Regions::flush`] or as a file leaves the cache.
pub struct Regions {
    dir: Option<PathBuf>,
    /// Each with when it was last used.
    cache: HashMap<RegionKey, (Region, u64)>,
    /// Eternal: the bytes of sections `cache` holds.
    bytes: usize,
    used: BTreeMap<u64, RegionKey>,
    clock: u64,
    /// Changed since last written.
    dirty: HashSet<RegionKey>,
}

impl Regions {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            cache: HashMap::new(),
            bytes: 0,
            used: BTreeMap::new(),
            clock: 0,
            dirty: HashSet::new(),
        }
    }

    pub fn set_dir(&mut self, dir: Option<PathBuf>) {
        self.dir = dir;
        // Nothing cached came from the new folder.
        self.cache.retain(|key, _| self.dirty.contains(key));
        self.used.retain(|_, key| self.dirty.contains(key));
        self.bytes = self.cache.values().map(|(region, _)| region.size()).sum();
    }

    fn path(&self, key: RegionKey) -> Option<PathBuf> {
        let RegionKey { level, x, z } = key;
        Some(self.dir.as_ref()?.join(format!("r.{level}.{x}.{z}.bin")))
    }

    /// `key`'s region, read from its file if it isn't cached.
    fn region(&mut self, key: RegionKey) -> &mut Region {
        self.clock += 1;
        let clock = self.clock;
        if let Some((_, used)) = self.cache.get_mut(&key) {
            self.used.remove(&*used);
            *used = clock;
            self.used.insert(clock, key);
        } else {
            let region = match self.path(key).map(std::fs::read) {
                Some(Ok(bytes)) => Region::read(&bytes).unwrap_or_else(|| {
                    tracing::warn!("Ignoring unreadable distant terrain region {key:?}");
                    Region::default()
                }),
                _ => Region::default(),
            };
            self.bytes += region.size();
            self.cache.insert(key, (region, clock));
            self.used.insert(clock, key);
            self.evict(key);
        }
        &mut self.cache.get_mut(&key).expect("just cached").0
    }

    /// Drops the least recently used past the cache's size, but `keep`,
    /// writing those changed first.
    fn evict(&mut self, keep: RegionKey) {
        while self.cache.len() > CACHE_SIZE || self.bytes > CACHE_BYTES {
            let Some((&clock, &key)) = self.used.first_key_value() else {
                break;
            };
            if key == keep {
                break;
            }
            self.used.remove(&clock);
            if let Some((mut region, _)) = self.cache.remove(&key) {
                self.bytes -= region.size();
                if self.dirty.remove(&key) {
                    self.write(key, &mut region);
                }
            }
        }
    }

    /// `key`'s stored bytes.
    pub fn get(&mut self, key: SectionKey) -> Option<&[u8]> {
        self.dir.as_ref()?;
        self.region(RegionKey::of(key))
            .sections
            .get(&key.pack())
            .map(|bytes| &**bytes)
    }

    /// Stores `bytes` as `key`'s (none to forget it: a missing section
    /// reads as unseen), and removes `retire`, a file that held it before,
    /// once that's on disk.
    pub fn put(&mut self, key: SectionKey, bytes: Option<Vec<u8>>, retire: Option<PathBuf>) {
        if self.dir.is_none() {
            return;
        }
        let region_key = RegionKey::of(key);
        let region = self.region(region_key);
        let stored = bytes.is_some();
        let added = bytes.as_ref().map_or(0, Vec::len);
        let old = match bytes {
            Some(bytes) => region.sections.insert(key.pack(), bytes.into()),
            None => region.sections.remove(&key.pack()),
        };
        let changed = stored || old.is_some();
        region.retire.extend(retire);
        let dirty = changed || !region.retire.is_empty();
        self.bytes = self.bytes + added - old.map_or(0, |old| old.len());
        if dirty {
            self.dirty.insert(region_key);
        }
        self.evict(region_key);
    }

    /// Writes every region changed since it was last written.
    pub fn flush(&mut self) {
        for key in std::mem::take(&mut self.dirty) {
            if let Some((mut region, used)) = self.cache.remove(&key) {
                self.write(key, &mut region);
                self.cache.insert(key, (region, used));
            }
        }
    }

    pub fn is_saved(&self) -> bool {
        self.dirty.is_empty()
    }

    /// Writes `region`'s file, or removes it once it holds nothing; then
    /// the files it took over.
    fn write(&self, key: RegionKey, region: &mut Region) {
        let Some(path) = self.path(key) else {
            return;
        };
        let written = if region.sections.is_empty() {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            std::fs::create_dir_all(path.parent().expect("a region file has a folder"))
                .and_then(|()| eternal_core::util::write_atomic(&path, &region.write()))
        };
        match written {
            Ok(()) => {
                for retired in region.retire.drain(..) {
                    let _ = std::fs::remove_file(retired);
                }
            }
            Err(error) => {
                tracing::warn!("Failed to save distant terrain {}: {error}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(level: u8, x: i32, y: i32, z: i32) -> SectionKey {
        SectionKey { level, x, y, z }
    }

    #[test]
    fn sections_share_files_and_come_back_after_eviction() {
        let dir = crate::distant::world::tests::temp_dir("regions");
        let mut regions = Regions::new(Some(dir.clone()));
        // More files than the cache holds, two sections in each.
        for i in 0..(CACHE_SIZE as i32 + 8) {
            regions.put(key(0, i * 16, 0, -3), Some(vec![i as u8; 10]), None);
            regions.put(key(0, i * 16 + 15, 5, -1), Some(vec![1, 2, 3]), None);
        }
        assert!(regions.cache.len() <= CACHE_SIZE);
        regions.flush();
        assert!(regions.is_saved());
        let files = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(files, CACHE_SIZE + 8, "a file per 16 sections across");

        let mut again = Regions::new(Some(dir.clone()));
        assert_eq!(again.get(key(0, 16, 0, -3)), Some(&[1u8; 10][..]));
        assert_eq!(again.get(key(0, 31, 5, -1)), Some(&[1, 2, 3][..]));
        assert_eq!(again.get(key(1, 16, 0, -3)), None, "another level's");
        // A file whose last section goes is removed.
        again.put(key(0, 0, 0, -3), None, None);
        again.put(key(0, 15, 5, -1), None, None);
        again.flush();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), CACHE_SIZE + 7);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Eternal: the cache keeps under its byte limit, and what it let go
    /// is read back from the files.
    #[test]
    fn the_cache_stays_under_its_bytes() {
        let dir = crate::distant::world::tests::temp_dir("regions-bytes");
        let mut regions = Regions::new(Some(dir.clone()));
        let big = CACHE_BYTES / 8;
        for i in 0..16 {
            regions.put(key(0, i * 16, 0, 0), Some(vec![i as u8; big]), None);
            assert!(regions.bytes <= CACHE_BYTES + big);
            let held: usize = regions.cache.values().map(|(r, _)| r.size()).sum();
            assert_eq!(regions.bytes, held);
        }
        assert!(regions.cache.len() < 16);
        regions.flush();
        let mut again = Regions::new(Some(dir.clone()));
        assert_eq!(again.get(key(0, 0, 0, 0)).map(<[u8]>::len), Some(big));
        assert_eq!(again.get(key(0, 15 * 16, 0, 0)).map(|b| b[0]), Some(15));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_taken_over_goes_only_once_its_region_is_written() {
        let dir = crate::distant::world::tests::temp_dir("regions-retire");
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.bin");
        std::fs::write(&old, b"old").unwrap();
        let mut regions = Regions::new(Some(dir.join("regions")));
        regions.put(key(0, 1, 2, 3), Some(vec![4]), Some(old.clone()));
        assert!(old.exists(), "kept until the region is on disk");
        regions.flush();
        assert!(!old.exists());
        assert_eq!(
            Regions::new(Some(dir.join("regions"))).get(key(0, 1, 2, 3)),
            Some(&[4u8][..])
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_reads_as_empty() {
        assert!(Region::read(b"PDTR\x01\0\0\0\x05\0\0\0").is_none());
        assert!(Region::read(b"nope").is_none());
        let mut region = Region::default();
        region.sections.insert(7, vec![9; 3].into());
        let bytes = region.write();
        assert_eq!(Region::read(&bytes).unwrap().sections[&7][..], [9, 9, 9]);
        assert!(Region::read(&bytes[..bytes.len() - 1]).is_none());
    }
}
