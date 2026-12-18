//! Vanilla `DataLayer`: one section's light as 4096 nibbles, lazily
//! materialized so homogeneous layers (all-0, all-15) stay allocation-free.
//! Clones share the bytes until one of them is written, like vanilla's
//! `swapSectionMap`, which copies a layer only when it changes.

use std::sync::Arc;

pub const LAYER_BYTES: usize = 2048;

/// A layer's nibbles, shared by its clones.
// Eternal: boxed apart from the `Arc`'s counts so the nibbles are one
// 2048-byte allocation. `Arc<[u8; 2048]>` is 2064 bytes with its counts,
// which mimalloc rounds up to its 2560-byte size class: a quarter more for
// every layer the client keeps. The counts are a 24-byte allocation of their
// own, and a read follows one more pointer, which stays in cache.
pub type SharedBytes = Arc<Box<[u8; LAYER_BYTES]>>;

/// A packet's layer bytes as [`SharedBytes`], or `None` unless there are
/// exactly [`LAYER_BYTES`] of them.
pub fn shared_bytes(bytes: &[u8]) -> Option<SharedBytes> {
    let boxed: Box<[u8; LAYER_BYTES]> = Box::<[u8]>::from(bytes).try_into().ok()?;
    Some(Arc::new(boxed))
}

#[derive(Clone)]
pub struct DataLayer {
    data: Option<SharedBytes>,
    default: u8,
}

impl Default for DataLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl DataLayer {
    pub fn new() -> Self {
        Self::filled(0)
    }

    pub fn filled(default: u8) -> Self {
        Self {
            data: None,
            default,
        }
    }

    pub fn from_bytes(data: SharedBytes) -> Self {
        Self {
            data: Some(data),
            default: 0,
        }
    }

    /// `y<<8 | z<<4 | x`; even indices take the low nibble.
    fn index(x: i32, y: i32, z: i32) -> usize {
        debug_assert!(
            (0..16).contains(&x) && (0..16).contains(&y) && (0..16).contains(&z),
            "DataLayer coords out of range: {x} {y} {z}"
        );
        (y as usize) << 8 | (z as usize) << 4 | x as usize
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        let Some(data) = &self.data else {
            return self.default;
        };
        let index = Self::index(x, y, z);
        data[index >> 1] >> (4 * (index & 1)) & 0xF
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, value: u8) {
        let index = Self::index(x, y, z);
        let data = self.materialize();
        let shift = 4 * (index & 1);
        data[index >> 1] = data[index >> 1] & !(0xF << shift) | (value & 0xF) << shift;
    }

    pub fn fill(&mut self, value: u8) {
        self.default = value;
        self.data = None;
    }

    /// Vanilla `isEmpty`: homogeneous zero.
    pub fn is_empty(&self) -> bool {
        self.data.is_none() && self.default == 0
    }

    /// The nibble bytes, or `None` for a homogeneous layer (vanilla
    /// `isDefinitelyHomogenous`).
    pub fn as_bytes(&self) -> Option<&[u8; LAYER_BYTES]> {
        self.data.as_deref().map(|bytes| &**bytes)
    }

    /// The bytes to write, copied first if another clone shares them.
    fn materialize(&mut self) -> &mut [u8; LAYER_BYTES] {
        let nibble = self.default & 0xF;
        let shared: &mut Arc<Box<[u8; LAYER_BYTES]>> = self
            .data
            .get_or_insert_with(|| Arc::new(Box::new([nibble | nibble << 4; LAYER_BYTES])));
        &mut **Arc::make_mut(shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nibble_layout_matches_vanilla() {
        let mut layer = DataLayer::new();
        assert!(layer.is_empty());
        layer.set(1, 2, 3, 15);
        // index = 2<<8 | 3<<4 | 1 = 561 (odd -> high nibble of byte 280).
        assert_eq!(layer.as_bytes().unwrap()[280], 0xF0);
        assert_eq!(layer.get(1, 2, 3), 15);
        assert_eq!(layer.get(0, 2, 3), 0);
        layer.set(0, 2, 3, 7);
        assert_eq!(layer.get(0, 2, 3), 7);
        assert_eq!(layer.get(1, 2, 3), 15);
        assert!(!layer.is_empty());
    }

    #[test]
    fn homogeneous_fill() {
        let mut layer = DataLayer::filled(15);
        assert_eq!(layer.get(0, 0, 0), 15);
        assert!(!layer.is_empty());
        assert!(layer.as_bytes().is_none());
        layer.set(5, 5, 5, 3);
        assert_eq!(layer.as_bytes().unwrap()[0], 0xFF);
        assert_eq!(layer.get(5, 5, 5), 3);
        assert_eq!(layer.get(6, 5, 5), 15);
        layer.fill(0);
        assert!(layer.is_empty());
        assert_eq!(layer.get(5, 5, 5), 0);
    }

    #[test]
    fn packet_bytes_need_a_whole_layer() {
        assert!(shared_bytes(&[0; LAYER_BYTES - 1]).is_none());
        assert!(shared_bytes(&[0; LAYER_BYTES + 1]).is_none());
        let mut bytes = [0u8; LAYER_BYTES];
        bytes[280] = 0xF0;
        let layer = DataLayer::from_bytes(shared_bytes(&bytes).unwrap());
        assert_eq!(layer.get(1, 2, 3), 15);
        assert_eq!(layer.as_bytes(), Some(&bytes));
    }

    #[test]
    fn clones_share_bytes_until_one_is_written() {
        let mut engine = DataLayer::new();
        engine.set(0, 0, 0, 9);
        let published = engine.clone();
        assert!(std::ptr::eq(
            engine.as_bytes().unwrap(),
            published.as_bytes().unwrap()
        ));
        engine.set(1, 0, 0, 4);
        assert!(!std::ptr::eq(
            engine.as_bytes().unwrap(),
            published.as_bytes().unwrap()
        ));
        assert_eq!(published.get(1, 0, 0), 0);
        assert_eq!(published.get(0, 0, 0), 9);
        assert_eq!(engine.get(1, 0, 0), 4);
    }
}
