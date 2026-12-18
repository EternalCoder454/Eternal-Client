//! Eternal: OptiFine's connected-texture properties files
//! (`assets/<ns>/optifine/ctm/**/*.properties`), as its `ctm.properties`
//! documentation describes them. Parsing only: tile images are looked up
//! later ([`super::build`]).

use std::collections::HashMap;

/// How a rule picks its tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// The full 47-tile method (also `glass`).
    Ctm,
    /// Five tiles built up into the 47.
    CtmCompact,
    /// Four tiles joining left and right (also `bookshelf`).
    Horizontal,
    /// Four tiles joining up and down.
    Vertical,
    HorizontalVertical,
    VerticalHorizontal,
    /// One tile, where the block above matches (also `sandstone`).
    Top,
    Random,
    Repeat,
    Fixed,
    /// The overlay methods draw their tile over the face, where a
    /// neighbour matches `connectTiles` or `connectBlocks`: by the 17-tile
    /// edge layout, the 47-tile ctm layout, at random, repeating, or one
    /// fixed tile.
    Overlay,
    OverlayCtm,
    OverlayRandom,
    OverlayRepeat,
    OverlayFixed,
}

impl Method {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "ctm" | "glass" => Self::Ctm,
            "ctm_compact" => Self::CtmCompact,
            "horizontal" | "bookshelf" => Self::Horizontal,
            "vertical" => Self::Vertical,
            "horizontal+vertical" | "h+v" => Self::HorizontalVertical,
            "vertical+horizontal" | "v+h" => Self::VerticalHorizontal,
            "top" | "sandstone" => Self::Top,
            "random" => Self::Random,
            "repeat" | "pattern" => Self::Repeat,
            "fixed" | "static" => Self::Fixed,
            "overlay" => Self::Overlay,
            "overlay_ctm" => Self::OverlayCtm,
            "overlay_random" => Self::OverlayRandom,
            "overlay_repeat" => Self::OverlayRepeat,
            "overlay_fixed" => Self::OverlayFixed,
            _ => return None,
        })
    }

    /// The fewest tiles the method needs.
    pub fn min_tiles(self) -> usize {
        match self {
            Self::Ctm => 47,
            Self::CtmCompact => 5,
            Self::Horizontal | Self::Vertical => 4,
            Self::HorizontalVertical | Self::VerticalHorizontal => 7,
            Self::Top | Self::Random | Self::Fixed | Self::Repeat => 1,
            Self::Overlay => 17,
            Self::OverlayCtm => 47,
            Self::OverlayRandom | Self::OverlayRepeat | Self::OverlayFixed => 1,
        }
    }

    /// Whether the rule draws over the face instead of replacing its tile.
    pub fn is_overlay(self) -> bool {
        matches!(
            self,
            Self::Overlay
                | Self::OverlayCtm
                | Self::OverlayRandom
                | Self::OverlayRepeat
                | Self::OverlayFixed
        )
    }
}

/// What a neighbour must share to join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connect {
    Block,
    Tile,
    State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symmetry {
    None,
    Opposite,
    All,
}

/// One `tiles` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileRef {
    /// An image, as a resource path in its namespace (`optifine/ctm/x/0.png`).
    Image { namespace: String, path: String },
    /// The face's own texture.
    Default,
    /// Try the next rule.
    Skip,
}

/// A `matchBlocks` entry: a block, and the property values it must have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockMatch {
    /// The block's id without `minecraft:`; another namespace keeps its own.
    pub block: String,
    pub properties: Vec<(String, Vec<String>)>,
}

impl BlockMatch {
    /// Whether a state of the block with `properties` matches.
    pub fn matches_properties<'a>(&self, get: impl Fn(&str) -> Option<&'a str>) -> bool {
        self.properties
            .iter()
            .all(|(key, values)| get(key).is_some_and(|v| values.iter().any(|w| w == v)))
    }
}

/// One properties file.
#[derive(Clone, Debug)]
pub struct CtmProperties {
    /// The file's resource path, which orders rules.
    pub source: String,
    pub method: Method,
    pub tiles: Vec<TileRef>,
    /// Texture keys as the atlas names them ([`normalize_texture`]).
    pub match_tiles: Vec<String>,
    pub match_blocks: Vec<BlockMatch>,
    pub weight: i32,
    /// Bit per `Direction` ordinal.
    pub faces: u8,
    pub connect: Connect,
    /// Inclusive Y ranges; empty for any height.
    pub heights: Vec<(i32, i32)>,
    /// The biomes it is limited to, as `plains`-style names without the
    /// `minecraft:`; empty for any biome.
    pub biomes: Vec<String>,
    /// Overlays: the neighbours that trigger it, as `matchTiles` and
    /// `matchBlocks` list theirs (both empty: the matched ones themselves).
    pub connect_tiles: Vec<String>,
    pub connect_blocks: Vec<BlockMatch>,
    /// Overlays: `tintIndex` (-1 for none) and the `tintBlock` whose colour
    /// it takes.
    pub tint_index: i32,
    pub tint_block: Option<String>,
    /// Overlays: `layer=translucent` (else cutout).
    pub translucent: bool,
    /// `ctm`: inside corners join whenever both their edges do, so no
    /// notch shows where the diagonal block is another kind.
    pub inner_seams: bool,
    pub weights: Vec<u32>,
    pub random_loops: u32,
    pub symmetry: Symmetry,
    pub width: u32,
    pub height: u32,
    /// `ctm.N=M` for the compact method: case N takes tile M.
    pub compact_overrides: Vec<(u8, usize)>,
}

/// All six faces.
pub const ALL_FACES: u8 = 0b11_1111;
/// The four sides: north, south, west, east.
pub const SIDE_FACES: u8 = 0b11_1100;

/// The key a texture goes by in the block atlas: vanilla block textures are
/// bare (`glass`), others keep their namespace and folder
/// (`ns:block/thing`, `item/stick`).
pub fn normalize_texture(name: &str) -> String {
    let name = name.trim();
    let name = name.strip_suffix(".png").unwrap_or(name);
    let (namespace, path) = match name.split_once(':') {
        Some((namespace, path)) => (namespace, path),
        None => ("minecraft", name),
    };
    let path = path.strip_prefix("textures/").unwrap_or(path);
    if namespace == "minecraft" {
        if let Some(rest) = path
            .strip_prefix("block/")
            .or_else(|| path.strip_prefix("blocks/"))
        {
            return rest.to_string();
        }
        return path.to_string();
    }
    format!("{namespace}:{path}")
}

/// Parses a `.properties` file at `namespace:path`. `None` when it can't
/// make a rule (unknown method, nothing to match); the reason is logged.
pub fn parse(namespace: &str, path: &str, text: &str) -> Option<CtmProperties> {
    let values = parse_lines(text);
    let get = |key: &str| values.get(key).map(String::as_str);
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let file = path.rsplit_once('/').map_or(path, |(_, file)| file);
    let stem = file.strip_suffix(".properties").unwrap_or(file);

    let method = match get("method") {
        Some(m) => match Method::parse(m.trim()) {
            Some(method) => method,
            None => {
                tracing::warn!("CTM {namespace}:{path}: unknown method {m}");
                return None;
            }
        },
        None => Method::Ctm,
    };

    let mut match_tiles: Vec<String> = get("matchTiles")
        .map(|v| v.split_whitespace().map(normalize_texture).collect())
        .unwrap_or_default();
    let mut match_blocks: Vec<BlockMatch> = get("matchBlocks")
        .map(|v| v.split_whitespace().filter_map(parse_block).collect())
        .unwrap_or_default();
    if match_tiles.is_empty() && match_blocks.is_empty() {
        // The file name stands in for what it matches.
        match stem.strip_prefix("block_") {
            Some(block) => match_blocks.extend(parse_block(block)),
            None => match_tiles.push(normalize_texture(stem)),
        }
    }
    if match_tiles.is_empty() && match_blocks.is_empty() {
        return None;
    }

    let tiles = get("tiles")
        .map(|v| parse_tiles(namespace, dir, v))
        .unwrap_or_default();

    let faces = get("faces").map_or(ALL_FACES, parse_faces);
    let connect = match get("connect").map(str::trim) {
        Some("block") => Connect::Block,
        Some("tile") => Connect::Tile,
        Some("state") => Connect::State,
        _ if match_blocks.is_empty() => Connect::Tile,
        _ => Connect::Block,
    };
    let mut heights: Vec<(i32, i32)> = get("heights")
        .map(|v| v.split_whitespace().filter_map(parse_range).collect())
        .unwrap_or_default();
    let min_height = get("minHeight").and_then(|v| v.trim().parse().ok());
    let max_height = get("maxHeight").and_then(|v| v.trim().parse().ok());
    if heights.is_empty() && (min_height.is_some() || max_height.is_some()) {
        heights.push((
            min_height.unwrap_or(i32::MIN),
            max_height.unwrap_or(i32::MAX),
        ));
    }
    let weights = get("weights")
        .map(|v| {
            v.split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    let symmetry = match get("symmetry").map(str::trim) {
        Some("opposite") => Symmetry::Opposite,
        Some("all") => Symmetry::All,
        _ => Symmetry::None,
    };
    let compact_overrides = values
        .iter()
        .filter_map(|(key, value)| {
            let case: u8 = key.strip_prefix("ctm.")?.parse().ok()?;
            let tile: usize = value.trim().parse().ok()?;
            (case < 47).then_some((case, tile))
        })
        .collect();

    Some(CtmProperties {
        source: format!("{namespace}:{path}"),
        method,
        tiles,
        match_tiles,
        match_blocks,
        weight: get("weight")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0),
        faces,
        connect,
        heights,
        biomes: get("biomes").map(parse_biomes).unwrap_or_default(),
        connect_tiles: get("connectTiles")
            .map(|v| v.split_whitespace().map(normalize_texture).collect())
            .unwrap_or_default(),
        connect_blocks: get("connectBlocks")
            .map(|v| v.split_whitespace().filter_map(parse_block).collect())
            .unwrap_or_default(),
        tint_index: get("tintIndex")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(-1),
        tint_block: get("tintBlock")
            .and_then(|v| v.split_whitespace().next())
            .map(|v| v.strip_prefix("minecraft:").unwrap_or(v).to_string()),
        translucent: get("layer").is_some_and(|v| v.trim().eq_ignore_ascii_case("translucent")),
        inner_seams: get("innerSeams").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")),
        weights,
        random_loops: get("randomLoops")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0u32)
            .min(9),
        symmetry,
        // Eternal: at most `MAX_TILES` each; a repeat needs width x height
        // tiles, so a larger one can't be valid, and 65536 overflowed the
        // tile arithmetic.
        width: get("width")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0u32)
            .min(MAX_TILES as u32),
        height: get("height")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0u32)
            .min(MAX_TILES as u32),
        compact_overrides,
    })
}

/// `key=value` lines (or `key: value`), `#` and `!` comments, and
/// backslash line continuations, as Java's `Properties` reads them.
pub(super) fn parse_lines(text: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    let mut pending = String::new();
    for line in text.lines() {
        let line = line.trim_start();
        if pending.is_empty() && (line.starts_with('#') || line.starts_with('!')) {
            continue;
        }
        if let Some(continued) = line.strip_suffix('\\') {
            pending.push_str(continued);
            continue;
        }
        pending.push_str(line);
        let entry = std::mem::take(&mut pending);
        let Some(split) = entry.find(['=', ':']) else {
            continue;
        };
        let key = entry[..split].trim();
        if key.is_empty() {
            continue;
        }
        values.insert(key.to_string(), entry[split + 1..].trim().to_string());
    }
    values
}

/// A `matchBlocks` entry: `[namespace:]name[:key=v1,v2...]`. Numeric ids
/// (before 1.13) are dropped.
fn parse_block(token: &str) -> Option<BlockMatch> {
    let parts: Vec<&str> = token.split(':').collect();
    let (namespace, name, properties) = match parts.as_slice() {
        [name] => ("minecraft", *name, &[][..]),
        [first, second, rest @ ..] if !second.contains('=') => (*first, *second, rest),
        [name, rest @ ..] => ("minecraft", *name, rest),
        [] => return None,
    };
    if name.is_empty() || name.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let block = if namespace == "minecraft" {
        name.to_string()
    } else {
        format!("{namespace}:{name}")
    };
    let properties = properties
        .iter()
        .filter_map(|p| {
            let (key, values) = p.split_once('=')?;
            Some((
                key.to_string(),
                values.split(',').map(str::to_string).collect(),
            ))
        })
        .collect();
    Some(BlockMatch { block, properties })
}

/// A `biomes` list: names in any case, spaces for underscores, `minecraft:`
/// optional.
fn parse_biomes(value: &str) -> Vec<String> {
    value
        .split_whitespace()
        .map(|b| {
            let b = b.strip_prefix("minecraft:").unwrap_or(b);
            b.to_ascii_lowercase().replace('-', "_")
        })
        .collect()
}

fn parse_faces(value: &str) -> u8 {
    value.split_whitespace().fold(0, |faces, face| {
        faces
            | match face {
                "bottom" | "down" => 1,
                "top" | "up" => 2,
                "north" => 4,
                "south" => 8,
                "west" => 16,
                "east" => 32,
                "sides" => SIDE_FACES,
                "all" => ALL_FACES,
                _ => 0,
            }
    })
}

/// `a`, `a-b`, with negative numbers in parentheses: `(-64)-0`.
fn parse_range(token: &str) -> Option<(i32, i32)> {
    let number = |s: &str| -> Option<i32> {
        let s = s.trim();
        s.strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(s)
            .parse()
            .ok()
    };
    if let Some(n) = number(token) {
        return Some((n, n));
    }
    // The split is the first `-` after the first number.
    let start = usize::from(token.starts_with('-'));
    let split = if token.starts_with('(') {
        token.find(')')? + 1
    } else {
        start + token[start..].find('-')?
    };
    let (low, high) = (&token[..split], token[split..].strip_prefix('-')?);
    let (low, high) = (number(low)?, number(high)?);
    Some((low.min(high), low.max(high)))
}

/// Eternal: the most tiles a `tiles` list keeps. `ctm` needs 47 and
/// `repeat`/`random` a few hundred at most; a server pack's `0-4294967295`
/// built four billion names.
const MAX_TILES: usize = 4096;

/// The `tiles` list, ranges expanded, relative names put in `dir`.
fn parse_tiles(namespace: &str, dir: &str, value: &str) -> Vec<TileRef> {
    let mut tiles = Vec::new();
    for token in value.split_whitespace() {
        if tiles.len() >= MAX_TILES {
            break;
        }
        match token {
            "<skip>" => tiles.push(TileRef::Skip),
            "<default>" => tiles.push(TileRef::Default),
            _ => {
                if let Some((a, b)) = token.split_once('-')
                    && let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>())
                {
                    for n in (a..=b).take(MAX_TILES - tiles.len()) {
                        tiles.push(tile_path(namespace, dir, &n.to_string()));
                    }
                    continue;
                }
                tiles.push(tile_path(namespace, dir, token));
            }
        }
    }
    tiles
}

fn tile_path(namespace: &str, dir: &str, name: &str) -> TileRef {
    let (namespace, name) = match name.split_once(':') {
        Some((ns, name)) => (ns, name),
        None => (namespace, name),
    };
    let name = name.strip_suffix(".png").unwrap_or(name);
    let path = if let Some(rest) = name.strip_prefix("~/") {
        format!("optifine/{rest}")
    } else if !name.contains('/') {
        if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        }
    } else if name.starts_with("textures/")
        || name.starts_with("optifine/")
        || name.starts_with("mcpatcher/")
    {
        name.to_string()
    } else {
        // A texture name such as `block/stone`.
        format!("textures/{name}")
    };
    TileRef::Image {
        namespace: namespace.to_string(),
        path: format!("{path}.png"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(path: &str) -> TileRef {
        TileRef::Image {
            namespace: "minecraft".into(),
            path: path.into(),
        }
    }

    #[test]
    fn a_full_ctm_file() {
        let text = "\
# glass
method=ctm
tiles=0-46
matchBlocks=minecraft:glass glass_pane
connect=block
faces=sides
innerSeams=true
";
        let p = parse("minecraft", "optifine/ctm/glass/glass.properties", text).unwrap();
        assert_eq!(p.method, Method::Ctm);
        assert_eq!(p.tiles.len(), 47);
        assert_eq!(p.tiles[0], image("optifine/ctm/glass/0.png"));
        assert_eq!(p.tiles[46], image("optifine/ctm/glass/46.png"));
        assert_eq!(p.match_blocks.len(), 2);
        assert_eq!(p.match_blocks[0].block, "glass");
        assert_eq!(p.match_blocks[1].block, "glass_pane");
        assert!(p.match_tiles.is_empty());
        assert_eq!(p.connect, Connect::Block);
        assert_eq!(p.faces, SIDE_FACES);
    }

    #[test]
    fn methods_and_aliases() {
        for (name, method) in [
            ("ctm", Method::Ctm),
            ("glass", Method::Ctm),
            ("ctm_compact", Method::CtmCompact),
            ("horizontal", Method::Horizontal),
            ("bookshelf", Method::Horizontal),
            ("vertical", Method::Vertical),
            ("horizontal+vertical", Method::HorizontalVertical),
            ("vertical+horizontal", Method::VerticalHorizontal),
            ("top", Method::Top),
            ("random", Method::Random),
            ("repeat", Method::Repeat),
            ("fixed", Method::Fixed),
            ("overlay_ctm", Method::OverlayCtm),
        ] {
            let p = parse(
                "minecraft",
                "optifine/ctm/a/stone.properties",
                &format!("method={name}\ntiles=0"),
            )
            .unwrap();
            assert_eq!(p.method, method, "{name}");
        }
        assert!(parse("minecraft", "optifine/ctm/a.properties", "method=bogus").is_none());
    }

    #[test]
    fn the_file_name_matches_when_nothing_else_does() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/block_bookshelf.properties",
            "method=horizontal\ntiles=0-3",
        )
        .unwrap();
        assert_eq!(p.match_blocks[0].block, "bookshelf");
        assert_eq!(p.connect, Connect::Block);
        let p = parse(
            "minecraft",
            "optifine/ctm/x/sandstone.properties",
            "method=top\ntiles=0",
        )
        .unwrap();
        assert_eq!(p.match_tiles, ["sandstone"]);
        assert_eq!(p.connect, Connect::Tile);
    }

    #[test]
    fn match_tiles_take_the_atlas_names() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "matchTiles=glass block/stone minecraft:block/dirt textures/block/sand.png mod:block/thing",
        )
        .unwrap();
        assert_eq!(
            p.match_tiles,
            ["glass", "stone", "dirt", "sand", "mod:block/thing"]
        );
    }

    #[test]
    fn block_properties() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "matchBlocks=minecraft:oak_log:axis=y,z quartz_pillar:axis=x mod:thing 20",
        )
        .unwrap();
        assert_eq!(p.match_blocks.len(), 3);
        assert_eq!(p.match_blocks[0].block, "oak_log");
        assert_eq!(
            p.match_blocks[0].properties,
            [("axis".to_string(), vec!["y".to_string(), "z".to_string()])]
        );
        assert!(p.match_blocks[0].matches_properties(|k| (k == "axis").then_some("z")));
        assert!(!p.match_blocks[0].matches_properties(|k| (k == "axis").then_some("x")));
        assert_eq!(p.match_blocks[1].block, "quartz_pillar");
        assert_eq!(p.match_blocks[2].block, "mod:thing");
    }

    #[test]
    fn tiles_of_every_form() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "tiles=0-2 name name2.png <skip> <default> ~/ctm/shared/1 optifine/ctm/y/3.png block/stone mod:optifine/z/4",
        )
        .unwrap();
        assert_eq!(
            p.tiles,
            [
                image("optifine/ctm/x/0.png"),
                image("optifine/ctm/x/1.png"),
                image("optifine/ctm/x/2.png"),
                image("optifine/ctm/x/name.png"),
                image("optifine/ctm/x/name2.png"),
                TileRef::Skip,
                TileRef::Default,
                image("optifine/ctm/shared/1.png"),
                image("optifine/ctm/y/3.png"),
                image("textures/block/stone.png"),
                TileRef::Image {
                    namespace: "mod".into(),
                    path: "optifine/z/4.png".into()
                },
            ]
        );
    }

    #[test]
    fn random_and_repeat_keys() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "method=random\ntiles=0-3\nweights=10 1 1 \\\n 5\nsymmetry=opposite\nrandomLoops=20\nmatchTiles=stone",
        )
        .unwrap();
        assert_eq!(p.weights, [10, 1, 1, 5]);
        assert_eq!(p.symmetry, Symmetry::Opposite);
        assert_eq!(p.random_loops, 9);
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "method=repeat\nwidth=2\nheight=3\ntiles=0-5\nmatchTiles=stone",
        )
        .unwrap();
        assert_eq!((p.width, p.height), (2, 3));
    }

    #[test]
    fn heights_and_faces() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "matchTiles=stone\nheights=0-64 (-64)-(-10) 100 -5-5\nfaces=top bottom east",
        )
        .unwrap();
        assert_eq!(p.heights, [(0, 64), (-64, -10), (100, 100), (-5, 5)]);
        assert_eq!(p.faces, 0b10_0011);
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "matchTiles=stone\nminHeight=10",
        )
        .unwrap();
        assert_eq!(p.heights, [(10, i32::MAX)]);
    }

    #[test]
    fn compact_overrides() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "method=ctm_compact\ntiles=0-6\nctm.46=5\nctm.17=6\nctm.99=1\nmatchTiles=stone",
        )
        .unwrap();
        let mut overrides = p.compact_overrides.clone();
        overrides.sort();
        assert_eq!(overrides, [(17, 6), (46, 5)]);
    }

    #[test]
    fn comments_and_blank_lines() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/a.properties",
            "# comment\n! also\n\n  matchTiles = stone  \nmethod: fixed\ntiles=0",
        )
        .unwrap();
        assert_eq!(p.method, Method::Fixed);
        assert_eq!(p.match_tiles, ["stone"]);
    }

    #[test]
    fn overlay_properties() {
        let p = parse(
            "minecraft",
            "optifine/ctm/x/grass_edge.properties",
            "method=overlay_ctm\nmatchBlocks=dirt coarse_dirt\nconnectBlocks=grass_block:snowy=false\n\
             connectTiles=grass_block_side minecraft:block/mycelium_side\ntintIndex=0\n\
             tintBlock=minecraft:grass_block\nlayer=translucent\ntiles=0-46",
        )
        .unwrap();
        assert_eq!(p.method, Method::OverlayCtm);
        assert!(p.method.is_overlay());
        assert_eq!(p.connect_blocks.len(), 1);
        assert_eq!(p.connect_blocks[0].block, "grass_block");
        assert_eq!(p.connect_tiles, ["grass_block_side", "mycelium_side"]);
        assert_eq!(p.tint_index, 0);
        assert_eq!(p.tint_block.as_deref(), Some("grass_block"));
        assert!(p.translucent);
        assert_eq!(p.tiles.len(), 47);
    }

    #[test]
    fn overlay_methods_and_their_tile_counts() {
        for (name, method, min) in [
            ("overlay", Method::Overlay, 17),
            ("overlay_ctm", Method::OverlayCtm, 47),
            ("overlay_random", Method::OverlayRandom, 1),
            ("overlay_repeat", Method::OverlayRepeat, 1),
            ("overlay_fixed", Method::OverlayFixed, 1),
        ] {
            let p = parse(
                "minecraft",
                "optifine/ctm/a/stone.properties",
                &format!("method={name}\ntiles=0"),
            )
            .unwrap();
            assert_eq!(p.method, method);
            assert_eq!(p.method.min_tiles(), min);
            assert!(!p.translucent, "cutout by default");
            assert_eq!(p.tint_index, -1);
        }
        assert!(
            parse(
                "minecraft",
                "optifine/ctm/a/s.properties",
                "method=overlay_x"
            )
            .is_none()
        );
    }

    #[test]
    fn biomes_heights_and_inner_seams() {
        let p = parse(
            "minecraft",
            "optifine/ctm/a/stone.properties",
            "method=ctm\ntiles=0-46\nbiomes=minecraft:Desert badlands Dark-Forest\n\
             minHeight=60\nmaxHeight=100\ninnerSeams=true",
        )
        .unwrap();
        assert_eq!(p.biomes, ["desert", "badlands", "dark_forest"]);
        assert_eq!(p.heights, [(60, 100)]);
        assert!(p.inner_seams);
        let p = parse(
            "minecraft",
            "optifine/ctm/a/stone.properties",
            "method=ctm\ntiles=0-46\nheights=64-100 (-64)-0",
        )
        .unwrap();
        assert!(p.biomes.is_empty() && !p.inner_seams);
        assert_eq!(p.heights, [(64, 100), (-64, 0)]);
    }
}
