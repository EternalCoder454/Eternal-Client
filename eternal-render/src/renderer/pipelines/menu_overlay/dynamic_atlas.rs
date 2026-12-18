//! Eternal: the string-keyed image atlas behind server favicons, player
//! faces, Modrinth pictures and chat's inline sprites and heads.
//!
//! It used to be rebuilt whole, each picture stretched to a cell of at least
//! 64 px, every time one arrived: with the tab list open on a busy server
//! that was 1-3 ms per skin, again for each one streaming in. Here each
//! picture keeps its own size, in shelves of cells a power of two tall, and
//! an update writes only the cells whose pictures changed; the atlas is
//! rebuilt only when it runs out of room (or is mostly empty).

use std::collections::HashMap;

/// The largest cell; bigger pictures (Modrinth's gallery shots) are scaled
/// down to it, as before.
const MAX_CELL: u32 = 256;

/// The smallest atlas side: room for 64 faces, so the first few skins don't
/// each grow it.
const MIN_SIDE: u32 = 64;

/// Spare room a rebuild leaves past what the pictures need, in texels, up to
/// the pictures' own area: skins streaming in on joining a server land in
/// it, not in another rebuild. Capped so a screen of 256 px pictures doesn't
/// double a big atlas.
const MAX_HEADROOM: u64 = 512 * 512;

/// What [`DynamicAtlas::update`] changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasChange {
    /// Same pictures, same places.
    Unchanged,
    /// Pictures moved in, out or within the current atlas: its regions
    /// changed, and its texels too if `pixels`.
    Updated { pixels: bool },
    /// A new atlas, of a new size: every texel and region.
    Rebuilt,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    origin: [u32; 2],
    /// The cell's side, a power of two.
    class: u32,
    /// The picture's side in the atlas, at most `class`.
    size: u32,
}

/// A row of same-sized cells, filled left to right.
struct Shelf {
    y: u32,
    class: u32,
    next_x: u32,
}

#[derive(Default)]
pub struct DynamicAtlas {
    width: u32,
    height: u32,
    /// The texture's texels, kept so a changed cell is written alone and the
    /// whole goes up with `TextureUploads::queue_rewrite`.
    pixels: Vec<u8>,
    shelves: Vec<Shelf>,
    /// The top of the rows no shelf holds yet.
    shelves_end: u32,
    /// Cells a picture left, by side, reused before a shelf grows.
    free: HashMap<u32, Vec<[u32; 2]>>,
    cells: HashMap<String, Cell>,
}

/// A picture's side in the atlas.
fn cell_size(src_size: u32) -> u32 {
    src_size.clamp(1, MAX_CELL)
}

impl DynamicAtlas {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Makes the atlas hold exactly `images` (key, square RGBA, side): new
    /// and changed ones are written, ones missing are dropped. A key given
    /// twice keeps its last picture, as the region map did.
    pub fn update(&mut self, images: &[(String, Vec<u8>, u32)]) -> AtlasChange {
        let wanted: HashMap<&str, usize> = images
            .iter()
            .enumerate()
            .map(|(i, (key, ..))| (key.as_str(), i))
            .collect();
        let mut layout = false;
        let mut pixels = false;

        // Cells whose picture left, or no longer fits their side, free up
        // first so the newcomers can take them.
        let gone: Vec<String> = self
            .cells
            .iter()
            .filter(|(key, cell)| match wanted.get(key.as_str()) {
                Some(&i) => cell_size(images[i].2).next_power_of_two() != cell.class,
                None => true,
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            if let Some(cell) = self.cells.remove(&key) {
                self.free.entry(cell.class).or_default().push(cell.origin);
                layout = true;
            }
        }

        for (i, (key, rgba, src_size)) in images.iter().enumerate() {
            if wanted.get(key.as_str()) != Some(&i) {
                continue;
            }
            let size = cell_size(*src_size);
            let cell = match self.cells.get_mut(key.as_str()) {
                Some(cell) => {
                    if cell.size != size {
                        cell.size = size;
                        layout = true;
                    }
                    *cell
                }
                None => {
                    let class = size.next_power_of_two();
                    let Some(origin) = self.allocate(class) else {
                        return self.rebuild(images, &wanted);
                    };
                    let cell = Cell {
                        origin,
                        class,
                        size,
                    };
                    self.cells.insert(key.clone(), cell);
                    layout = true;
                    cell
                }
            };
            pixels |= self.write(cell, rgba, *src_size);
        }

        // Mostly empty, as after leaving a screen of big pictures: shrunk,
        // rather than holding the memory.
        let area = u64::from(self.width) * u64::from(self.height);
        if area > 4 * u64::from(MIN_SIDE * MIN_SIDE) && self.live_area() * 8 < area {
            return self.rebuild(images, &wanted);
        }

        match (layout, pixels) {
            (false, false) => AtlasChange::Unchanged,
            _ => AtlasChange::Updated { pixels },
        }
    }

    /// Each picture's UVs: `[u0, v0, u1, v1]` over its own texels.
    pub fn regions(&self) -> HashMap<String, [f32; 4]> {
        let (w, h) = (self.width as f32, self.height as f32);
        self.cells
            .iter()
            .map(|(key, cell)| {
                let [x, y] = cell.origin;
                let region = [
                    x as f32 / w,
                    y as f32 / h,
                    (x + cell.size) as f32 / w,
                    (y + cell.size) as f32 / h,
                ];
                (key.clone(), region)
            })
            .collect()
    }

    /// The texels the cells take, by their full side.
    fn live_area(&self) -> u64 {
        self.cells
            .values()
            .map(|cell| u64::from(cell.class) * u64::from(cell.class))
            .sum()
    }

    /// A free cell `class` texels square: one a picture left, then the next
    /// in a shelf of that side, then a new shelf below the others.
    fn allocate(&mut self, class: u32) -> Option<[u32; 2]> {
        if let Some(origin) = self.free.get_mut(&class).and_then(Vec::pop) {
            return Some(origin);
        }
        let width = self.width;
        if let Some(shelf) = self
            .shelves
            .iter_mut()
            .find(|shelf| shelf.class == class && shelf.next_x + class <= width)
        {
            let origin = [shelf.next_x, shelf.y];
            shelf.next_x += class;
            return Some(origin);
        }
        if class > width || self.shelves_end + class > self.height {
            return None;
        }
        let y = self.shelves_end;
        self.shelves.push(Shelf {
            y,
            class,
            next_x: class,
        });
        self.shelves_end += class;
        Some([0, y])
    }

    /// Packs every picture into a new atlas sized for them and some more.
    fn rebuild(
        &mut self,
        images: &[(String, Vec<u8>, u32)],
        wanted: &HashMap<&str, usize>,
    ) -> AtlasChange {
        // Biggest first, so the small cells fill the shelves' ends.
        let mut order: Vec<(usize, u32, u32)> = wanted
            .values()
            .map(|&i| {
                let size = cell_size(images[i].2);
                (i, size, size.next_power_of_two())
            })
            .collect();
        order.sort_unstable_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        let max_class = order.first().map_or(1, |&(_, _, class)| class);
        let area: u64 = order
            .iter()
            .map(|&(_, _, class)| u64::from(class) * u64::from(class))
            .sum();
        let target = area + area.min(MAX_HEADROOM);
        // A power-of-two class always divides the width, so shelves of every
        // side end flush with it.
        let width = ((target as f64).sqrt().ceil() as u32)
            .max(MIN_SIDE)
            .next_multiple_of(max_class);

        *self = Self {
            width,
            height: u32::MAX,
            ..Self::default()
        };
        let mut placed = Vec::with_capacity(order.len());
        for &(i, size, class) in &order {
            // The height is unbounded while packing, and no class is wider
            // than the width.
            let origin = self.allocate(class).unwrap_or([0, 0]);
            let cell = Cell {
                origin,
                class,
                size,
            };
            self.cells.insert(images[i].0.clone(), cell);
            placed.push((i, cell));
        }
        let headroom = ((target - area).div_ceil(u64::from(width)) as u32).max(max_class);
        self.height = (self.shelves_end + headroom).max(MIN_SIDE);
        self.pixels = vec![0; self.width as usize * self.height as usize * 4];
        for (i, cell) in placed {
            let (_, rgba, src_size) = &images[i];
            self.write(cell, rgba, *src_size);
        }
        AtlasChange::Rebuilt
    }

    /// Writes `rgba`, `src_size` texels square, into `cell`, row by row;
    /// whether any texel changed. A picture bigger than its cell is scaled
    /// down nearest-neighbour; texels past a short buffer stay clear.
    fn write(&mut self, cell: Cell, rgba: &[u8], src_size: u32) -> bool {
        let size = cell.size as usize;
        let src = src_size as usize;
        let row_bytes = size * 4;
        let stride = self.width as usize * 4;
        let [x, y] = cell.origin;
        let first = y as usize * stride + x as usize * 4;
        let direct = src == size && rgba.len() >= size * row_bytes;
        // The source column for each atlas column, once per picture rather
        // than a division per texel.
        let columns: Vec<usize> = if direct {
            Vec::new()
        } else {
            (0..size)
                .map(|px| (px * src / size).min(src.saturating_sub(1)))
                .collect()
        };
        let mut scaled = vec![0u8; if direct { 0 } else { row_bytes }];
        let mut changed = false;
        for row in 0..size {
            let source: &[u8] = if direct {
                &rgba[row * row_bytes..(row + 1) * row_bytes]
            } else {
                let sy = (row * src / size).min(src.saturating_sub(1));
                for (texel, &sx) in scaled.chunks_exact_mut(4).zip(&columns) {
                    let offset = (sy * src + sx) * 4;
                    match rgba.get(offset..offset + 4) {
                        Some(from) => texel.copy_from_slice(from),
                        None => texel.fill(0),
                    }
                }
                &scaled[..]
            };
            let start = first + row * stride;
            let dest = &mut self.pixels[start..start + row_bytes];
            if *dest != *source {
                dest.copy_from_slice(source);
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(key: &str, shade: u8) -> (String, Vec<u8>, u32) {
        (key.to_owned(), vec![shade; 8 * 8 * 4], 8)
    }

    fn texel(atlas: &DynamicAtlas, key: &str, x: u32, y: u32) -> [u8; 4] {
        let cell = atlas.cells[key];
        let offset = (((cell.origin[1] + y) * atlas.width() + cell.origin[0] + x) * 4) as usize;
        atlas.pixels()[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn faces_take_eight_texel_cells() {
        let mut atlas = DynamicAtlas::default();
        let faces: Vec<_> = (0..10).map(|i| face(&i.to_string(), i as u8)).collect();
        assert_eq!(atlas.update(&faces), AtlasChange::Rebuilt);
        assert_eq!((atlas.width(), atlas.height()), (MIN_SIDE, MIN_SIDE));
        let regions = atlas.regions();
        let [u0, v0, u1, v1] = regions["3"];
        assert_eq!((u1 - u0) * atlas.width() as f32, 8.0);
        assert_eq!((v1 - v0) * atlas.height() as f32, 8.0);
        assert_eq!(texel(&atlas, "3", 7, 7), [3; 4]);
    }

    #[test]
    fn a_new_or_changed_face_is_written_in_place() {
        let mut atlas = DynamicAtlas::default();
        let mut faces: Vec<_> = (0..10).map(|i| face(&i.to_string(), i as u8)).collect();
        atlas.update(&faces);
        let before = atlas.regions();
        assert_eq!(atlas.update(&faces), AtlasChange::Unchanged);

        faces[4].1.fill(200);
        assert_eq!(atlas.update(&faces), AtlasChange::Updated { pixels: true });
        assert_eq!(texel(&atlas, "4", 0, 0), [200; 4]);
        assert_eq!(atlas.regions()["4"], before["4"]);

        faces.push(face("new", 77));
        assert_eq!(atlas.update(&faces), AtlasChange::Updated { pixels: true });
        assert_eq!(texel(&atlas, "new", 5, 5), [77; 4]);
        assert_eq!(atlas.regions()["0"], before["0"]);
    }

    #[test]
    fn a_dropped_key_leaves_the_regions_and_frees_its_cell() {
        let mut atlas = DynamicAtlas::default();
        let mut faces: Vec<_> = (0..3).map(|i| face(&i.to_string(), 1)).collect();
        atlas.update(&faces);
        let freed = atlas.cells["2"].origin;
        faces.pop();
        assert_eq!(atlas.update(&faces), AtlasChange::Updated { pixels: false });
        assert!(!atlas.regions().contains_key("2"));
        faces.push(face("other", 9));
        atlas.update(&faces);
        assert_eq!(atlas.cells["other"].origin, freed);
    }

    #[test]
    fn a_full_atlas_grows() {
        let mut atlas = DynamicAtlas::default();
        let mut faces = vec![face("0", 0)];
        assert_eq!(atlas.update(&faces), AtlasChange::Rebuilt);
        // Skins streaming in fill the first atlas's 64 cells in place.
        for i in 1..64 {
            faces.push(face(&i.to_string(), i as u8));
            assert_eq!(atlas.update(&faces), AtlasChange::Updated { pixels: true });
        }
        faces.push(face("64", 64));
        assert_eq!(atlas.update(&faces), AtlasChange::Rebuilt);
        assert_eq!(atlas.regions().len(), 65);
        for (i, (key, _, _)) in faces.iter().enumerate() {
            assert_eq!(texel(&atlas, key, 2, 2), [i as u8; 4]);
        }
    }

    #[test]
    fn favicons_and_faces_keep_their_own_sizes() {
        let mut atlas = DynamicAtlas::default();
        let images = vec![
            ("server".to_owned(), vec![5; 64 * 64 * 4], 64),
            face("face", 6),
        ];
        atlas.update(&images);
        assert_eq!(atlas.cells["server"].size, 64);
        assert_eq!(atlas.cells["face"].size, 8);
        assert_eq!(texel(&atlas, "server", 63, 63), [5; 4]);
        assert_eq!(texel(&atlas, "face", 7, 0), [6; 4]);
    }

    #[test]
    fn a_big_picture_is_scaled_down_to_the_largest_cell() {
        let mut atlas = DynamicAtlas::default();
        // The left half 1, the right half 2.
        let src = 512usize;
        let mut rgba = vec![0u8; src * src * 4];
        for (i, texel) in rgba.chunks_exact_mut(4).enumerate() {
            texel.fill(if i % src < src / 2 { 1 } else { 2 });
        }
        atlas.update(&[("shot".to_owned(), rgba, src as u32)]);
        assert_eq!(atlas.cells["shot"].size, MAX_CELL);
        assert_eq!(texel(&atlas, "shot", 127, 9), [1; 4]);
        assert_eq!(texel(&atlas, "shot", 128, 9), [2; 4]);
    }

    #[test]
    fn a_short_buffer_leaves_texels_clear() {
        let mut atlas = DynamicAtlas::default();
        atlas.update(&[("short".to_owned(), vec![9; 8 * 4], 8)]);
        assert_eq!(texel(&atlas, "short", 7, 0), [9; 4]);
        assert_eq!(texel(&atlas, "short", 0, 1), [0; 4]);
    }
}
