//! Eternal: filled maps' pictures, as vanilla's `MapItemSavedData` keeps them
//! on the client: the server sends each map's colours and decorations
//! (`ClientboundMapItemDataPacket`), and the held map and framed maps draw
//! them.

use std::collections::HashMap;

use pomme_item::ItemStackData;
use pomme_registry::builtin::DataComponentKind;

/// A map's side, in pixels (`MapRenderer.WIDTH`, `HEIGHT`).
pub const MAP_SIZE: usize = 128;

/// One of a map's markers (`MapDecoration`).
#[derive(Clone, Debug, PartialEq)]
pub struct MapDecoration {
    /// The `map_decoration_type` registry id.
    pub kind: u32,
    /// Map space, -128..127 across the map.
    pub x: i8,
    pub y: i8,
    /// Sixteenths of a turn.
    pub rot: i8,
    /// The marker's label, as component NBT.
    pub name: Option<Box<[u8]>>,
}

/// A rectangle of new colours (`MapItemSavedData.MapPatch`).
#[derive(Clone, Debug, PartialEq)]
pub struct MapPatch {
    pub start_x: u8,
    pub start_y: u8,
    pub width: u8,
    pub height: u8,
    /// Row by row, `width` a row.
    pub colors: Vec<u8>,
}

/// `ClientboundMapItemDataPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct MapUpdate {
    pub id: i32,
    pub scale: i8,
    pub locked: bool,
    /// `None` leaves the map's decorations as they are.
    pub decorations: Option<Vec<MapDecoration>>,
    pub patch: Option<MapPatch>,
}

/// One map's picture (`MapItemSavedData`).
#[derive(Clone)]
pub struct MapData {
    pub scale: i8,
    pub locked: bool,
    /// Packed colour ids (`MapColor.getPackedId`), row by row.
    pub colors: Box<[u8; MAP_SIZE * MAP_SIZE]>,
    pub decorations: Vec<MapDecoration>,
    /// Bumped by every change to `colors`, for the renderer to upload.
    pub version: u64,
}

impl MapData {
    fn new(scale: i8, locked: bool) -> Self {
        Self {
            scale,
            locked,
            colors: Box::new([0; MAP_SIZE * MAP_SIZE]),
            decorations: Vec::new(),
            version: 0,
        }
    }

    /// The picture as RGBA, transparent where nothing was drawn.
    pub fn rgba(&self) -> Vec<u8> {
        self.colors
            .iter()
            .flat_map(|&packed| packed_color(packed))
            .collect()
    }
}

/// The client's maps (`ClientLevel`'s map data), kept for the session:
/// vanilla carries them over a respawn.
#[derive(Default)]
pub struct MapStore {
    maps: HashMap<i32, MapData>,
    next_version: u64,
}

impl MapStore {
    /// Eternal: forgets every map, for a proxy's switch to another server
    /// (its ids name other pictures); the version keeps counting.
    pub fn clear(&mut self) {
        self.maps.clear();
    }

    pub fn get(&self, id: i32) -> Option<&MapData> {
        self.maps.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (i32, &MapData)> {
        self.maps.iter().map(|(&id, data)| (id, data))
    }

    /// `ClientPacketListener.handleMapItemData`: a map it hasn't seen is made
    /// with the packet's scale and lock, then the packet applied
    /// (`ClientboundMapItemDataPacket.applyToMap`).
    pub fn apply(&mut self, update: MapUpdate) {
        let data = self
            .maps
            .entry(update.id)
            .or_insert_with(|| MapData::new(update.scale, update.locked));
        data.scale = update.scale;
        data.locked = update.locked;
        if let Some(decorations) = update.decorations {
            data.decorations = decorations;
        }
        if let Some(patch) = update.patch {
            // `MapPatch.applyToMap`, through `setColor`'s bounds.
            for dy in 0..usize::from(patch.height) {
                for dx in 0..usize::from(patch.width) {
                    let (x, y) = (
                        usize::from(patch.start_x) + dx,
                        usize::from(patch.start_y) + dy,
                    );
                    let Some(&color) = patch.colors.get(dx + dy * usize::from(patch.width)) else {
                        continue;
                    };
                    if x < MAP_SIZE && y < MAP_SIZE {
                        data.colors[x + y * MAP_SIZE] = color;
                    }
                }
            }
            self.next_version += 1;
            data.version = self.next_version;
        }
    }
}

/// The map a stack shows: its `map_id` component.
pub fn map_id(stack: &ItemStackData) -> Option<i32> {
    let bytes = stack.component_patch.get(DataComponentKind::MapId)?;
    pomme_protocol::codec::Reader::new(bytes).var_i32().ok()
}

/// `MapColor`'s base colours by id; 0, `NONE`, is transparent.
const MAP_COLORS: [u32; 62] = [
    0x000000, 0x7fb238, 0xf7e9a3, 0xc7c7c7, 0xff0000, 0xa0a0ff, 0xa7a7a7, 0x007c00, 0xffffff,
    0xa4a8b8, 0x976d4d, 0x707070, 0x4040ff, 0x8f7748, 0xfffcf5, 0xd87f33, 0xb24cd8, 0x6699d8,
    0xe5e533, 0x7fcc19, 0xf27fa5, 0x4c4c4c, 0x999999, 0x4c7f99, 0x7f3fb2, 0x334cb2, 0x664c33,
    0x667f33, 0x993333, 0x191919, 0xfaee4d, 0x5cdbd5, 0x4a80ff, 0x00d93a, 0x815631, 0x700200,
    0xd1b1a1, 0x9f5224, 0x95576c, 0x706c8a, 0xba8524, 0x677535, 0xa04d4e, 0x392923, 0x876b62,
    0x575c5c, 0x7a4958, 0x4c3e5c, 0x4c3223, 0x4c522a, 0x8e3c2e, 0x251610, 0xbd3031, 0x943f61,
    0x5c191d, 0x167e86, 0x3a8e8c, 0x562c3e, 0x14b485, 0x646464, 0xd8af93, 0x7fa796,
];

/// `MapColor.Brightness`'s modifiers, by the packed id's low two bits.
const BRIGHTNESS: [u32; 4] = [180, 220, 255, 135];

/// `MapColor.getColorFromPackedId` as RGBA bytes.
pub fn packed_color(packed: u8) -> [u8; 4] {
    let id = usize::from(packed >> 2);
    match MAP_COLORS.get(id) {
        Some(&color) if id != 0 => {
            // `ARGB.scaleRGB`.
            let modifier = BRIGHTNESS[usize::from(packed & 3)];
            let channel = |shift: u32| ((color >> shift & 0xff) * modifier / 255) as u8;
            [channel(16), channel(8), channel(0), 255]
        }
        _ => [0; 4],
    }
}

/// `MapDecorationTypes`, in registry order: each type's sprite under
/// `textures/map/decorations/`, and whether it shows on a framed map.
pub const DECORATION_TYPES: [(&str, bool); 40] = [
    ("player", false),
    ("frame", true),
    ("red_marker", false),
    ("blue_marker", false),
    ("target_x", true),
    ("target_point", true),
    ("player_off_map", false),
    ("player_off_limits", false),
    ("woodland_mansion", true),
    ("ocean_monument", true),
    ("white_banner", true),
    ("orange_banner", true),
    ("magenta_banner", true),
    ("light_blue_banner", true),
    ("yellow_banner", true),
    ("lime_banner", true),
    ("pink_banner", true),
    ("gray_banner", true),
    ("light_gray_banner", true),
    ("cyan_banner", true),
    ("purple_banner", true),
    ("blue_banner", true),
    ("brown_banner", true),
    ("green_banner", true),
    ("red_banner", true),
    ("black_banner", true),
    ("red_x", true),
    ("desert_village", true),
    ("plains_village", true),
    ("savanna_village", true),
    ("snowy_village", true),
    ("taiga_village", true),
    ("jungle_temple", true),
    ("swamp_hut", true),
    ("trial_chambers", true),
    ("abandoned_camp", true),
    ("ancient_city", true),
    ("desert_pyramid", true),
    ("mineshaft", true),
    ("warm_ocean_ruins", true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_colors_scale_by_brightness_and_none_is_clear() {
        // GRASS 0x7fb238: NORMAL (1) is 220/255 of it, HIGH (2) itself.
        assert_eq!(packed_color(1 << 2 | 2), [0x7f, 0xb2, 0x38, 255]);
        assert_eq!(
            packed_color(1 << 2 | 1),
            [
                (0x7f * 220 / 255) as u8,
                (0xb2 * 220 / 255) as u8,
                (0x38 * 220 / 255) as u8,
                255
            ]
        );
        assert_eq!(packed_color(0), [0; 4]);
        assert_eq!(packed_color(3), [0; 4]);
        // Past the last colour, as `byIdUnsafe` finds nothing.
        assert_eq!(packed_color(62 << 2), [0; 4]);
    }

    #[test]
    fn a_patch_lands_where_it_says_and_bumps_the_version() {
        let mut maps = MapStore::default();
        maps.apply(MapUpdate {
            id: 7,
            scale: 0,
            locked: true,
            decorations: None,
            patch: Some(MapPatch {
                start_x: 126,
                start_y: 3,
                width: 4,
                height: 1,
                colors: vec![5, 6, 7, 8],
            }),
        });
        let map = maps.get(7).unwrap();
        assert_eq!(map.colors[126 + 3 * MAP_SIZE], 5);
        assert_eq!(map.colors[127 + 3 * MAP_SIZE], 6);
        // The two past the edge are dropped, not wrapped.
        assert_eq!(map.colors[4 * MAP_SIZE], 0);
        let first = map.version;
        assert!(first > 0);
        maps.apply(MapUpdate {
            id: 7,
            scale: 0,
            locked: true,
            decorations: Some(Vec::new()),
            patch: None,
        });
        assert_eq!(maps.get(7).unwrap().version, first);
    }
}
