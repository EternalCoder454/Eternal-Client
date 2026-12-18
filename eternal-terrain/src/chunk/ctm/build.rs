//! Eternal: turns the resources' connected-texture files, and the built-in
//! connected glass, into images for the block atlas ([`CtmPlan::build`]) and
//! then, once the atlas is packed, into the mesher's [`CtmTable`]
//! ([`CtmPlan::resolve`]).

use std::collections::HashMap;
use std::io;

use eternal_bake::model::TextureId;
use eternal_resources::managers::ResourceManager;
use eternal_resources::{ResourceContent, ResourceId};

use super::overlay::OverlayTint;
use super::properties::{self, CtmProperties, Method, TileRef};
use super::{CtmTable, Rule, Tile, glass, layout};
use crate::chunk::atlas::AtlasRegion;

/// The packs' `optifine/` and `mcpatcher/` files: rule files and images.
#[derive(Default)]
pub struct CtmInputs {
    properties: Vec<(ResourceId, ResourceContent)>,
    images: HashMap<ResourceId, ResourceContent>,
    /// `emissive.properties`' suffix: `_e` and the like.
    emissive_suffix: Option<String>,
}

impl CtmInputs {
    pub fn prepare(resources: &dyn ResourceManager) -> io::Result<Self> {
        let mut inputs = Self::default();
        for root in ["optifine", "mcpatcher"] {
            let listed = resources.list_resources(root, &|id| {
                let path = id.path();
                path.ends_with(".png")
                    || (path.ends_with(".properties")
                        && (path.contains("/ctm/") || path == "optifine/emissive.properties"))
            })?;
            for (id, resource) in listed {
                let content = resource.content().clone();
                if id.path().ends_with(".png") {
                    inputs.images.insert(id, content);
                } else if id.path().ends_with("emissive.properties") {
                    if let Ok(bytes) = content.read_bytes(1 << 16) {
                        let text = String::from_utf8_lossy(&bytes);
                        inputs.emissive_suffix = super::emissive::parse_suffix(&text);
                    }
                } else {
                    inputs.properties.push((id, content));
                }
            }
        }
        Ok(inputs)
    }
}

/// An image the atlas packs for connected textures.
pub struct CtmImage {
    /// Its atlas name, which no texture key can clash with.
    pub name: String,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The texture whose mipmap settings it takes, if any.
    pub like: Option<String>,
}

enum Planned {
    Image(String),
    Default,
    Skip,
}

struct PlannedRule {
    props: CtmProperties,
    tiles: Vec<Planned>,
    /// Built-in glass: the texture it replaces and the blocks it joins.
    builtin: Option<(String, Vec<String>)>,
}

/// What the rules need from the atlas.
pub struct CtmPlan {
    rules: Vec<PlannedRule>,
    pub images: Vec<CtmImage>,
    /// Emissive sprites: the texture's index and its image's name.
    emissive: Vec<(usize, String)>,
}

/// A loaded tile image: its index in `images`.
type Loaded = Option<usize>;

struct Builder<'a> {
    images: Vec<CtmImage>,
    loaded: HashMap<(String, String), Loaded>,
    inputs: &'a CtmInputs,
    read_texture: &'a dyn Fn(&ResourceId) -> Option<ResourceContent>,
    align: u32,
}

impl Builder<'_> {
    /// The tile image at `namespace:path`, loaded once.
    fn load(&mut self, namespace: &str, path: &str) -> Loaded {
        let key = (namespace.to_string(), path.to_string());
        if let Some(&loaded) = self.loaded.get(&key) {
            return loaded;
        }
        let loaded = self.read(namespace, path);
        self.loaded.insert(key, loaded);
        loaded
    }

    fn read(&mut self, namespace: &str, path: &str) -> Loaded {
        let id = ResourceId::from_parts(namespace, path).ok()?;
        let content = match self.inputs.images.get(&id) {
            Some(content) => content.clone(),
            None => (self.read_texture)(&id)?,
        };
        let (mut rgba, width, mut height) = eternal_resources::png::load_resource_png(&content)?;
        // An animation strip: its first frame.
        if height > width && height % width == 0 {
            height = width;
            rgba.truncate((width * height * 4) as usize);
        }
        if width % self.align != 0 || height % self.align != 0 {
            tracing::warn!(
                "CTM tile {namespace}:{path} is {width}x{height}, not a multiple of {}; skipped",
                self.align
            );
            return None;
        }
        self.images.push(CtmImage {
            name: format!("eternal_ctm/{namespace}/{path}"),
            rgba,
            width,
            height,
            like: None,
        });
        Some(self.images.len() - 1)
    }

    /// The rule's tiles, loaded; `None` when one can't be.
    fn plan_tiles(&mut self, props: &CtmProperties) -> Option<Vec<Planned>> {
        props
            .tiles
            .iter()
            .map(|tile| match tile {
                TileRef::Default => Some(Planned::Default),
                TileRef::Skip => Some(Planned::Skip),
                TileRef::Image { namespace, path } => {
                    let index = self.load(namespace, path);
                    if index.is_none() {
                        tracing::warn!("CTM {}: no tile {namespace}:{path}", props.source);
                    }
                    Some(Planned::Image(self.images[index?].name.clone()))
                }
            })
            .collect()
    }

    /// `ctm_compact`'s five tiles built up into the 47 cases, then the
    /// `ctm.N` overrides.
    fn compact(&mut self, props: &CtmProperties, tiles: Vec<Planned>) -> Option<Vec<Planned>> {
        let index_of = |planned: &Planned, images: &[CtmImage]| match planned {
            Planned::Image(name) => images.iter().position(|i| &i.name == name),
            _ => None,
        };
        let five: Vec<usize> = tiles[..5]
            .iter()
            .map(|t| index_of(t, &self.images))
            .collect::<Option<_>>()?;
        let (width, height) = (self.images[five[0]].width, self.images[five[0]].height);
        if five
            .iter()
            .any(|&i| (self.images[i].width, self.images[i].height) != (width, height))
        {
            tracing::warn!("CTM {}: compact tiles differ in size", props.source);
            return None;
        }
        let mut out = Vec::with_capacity(47);
        for (case_index, &case) in layout::CASES.iter().enumerate() {
            if let Some(&(_, tile)) = props
                .compact_overrides
                .iter()
                .find(|(n, _)| usize::from(*n) == case_index)
            {
                out.push(match tiles.get(tile) {
                    Some(Planned::Image(name)) => Planned::Image(name.clone()),
                    Some(Planned::Skip) => Planned::Skip,
                    _ => Planned::Default,
                });
                continue;
            }
            let quarters = layout::compact_quarters(case);
            // Whole tiles need no new image.
            if quarters.iter().all(|&q| q == quarters[0]) {
                out.push(Planned::Image(self.images[five[quarters[0]]].name.clone()));
                continue;
            }
            let refs: [&[u8]; 5] = std::array::from_fn(|i| &self.images[five[i]].rgba[..]);
            let rgba = layout::compose_compact(refs, width, height, case);
            let name = format!("eternal_ctm/compact/{}/{case_index}", props.source);
            self.images.push(CtmImage {
                name: name.clone(),
                rgba,
                width,
                height,
                like: None,
            });
            out.push(Planned::Image(name));
        }
        Some(out)
    }
}

impl CtmPlan {
    /// Reads every rule file, loads its tiles and makes the built-in glass
    /// tiles from `base`'s glass textures. `budget` caps the images; rules
    /// past it are dropped (pack rules come first). Images must be multiples
    /// of `align` texels, the atlas's mip alignment.
    #[allow(clippy::type_complexity)]
    pub fn build(
        inputs: &CtmInputs,
        read_texture: &dyn Fn(&ResourceId) -> Option<ResourceContent>,
        base: &dyn Fn(&str) -> Option<(Vec<u8>, u32, u32)>,
        budget: usize,
        align: u32,
    ) -> Self {
        let mut parsed: Vec<CtmProperties> = Vec::new();
        for (id, content) in &inputs.properties {
            let Ok(bytes) = content.read_bytes(1 << 20) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let Some(props) = properties::parse(id.namespace(), id.path(), &text) else {
                continue;
            };
            parsed.push(props);
        }
        // Highest weight first, then by file name.
        parsed.sort_by(|a, b| {
            b.weight
                .cmp(&a.weight)
                .then_with(|| a.source.cmp(&b.source))
        });

        let mut builder = Builder {
            images: Vec::new(),
            loaded: HashMap::new(),
            inputs,
            read_texture,
            align: align.max(1),
        };
        let mut rules = Vec::new();
        let mut dropped = 0;
        for props in parsed {
            let before = builder.images.len();
            let Some(rule) = Self::plan_rule(&mut builder, props) else {
                continue;
            };
            if builder.images.len() > budget {
                builder.images.truncate(before);
                builder.loaded.retain(|_, l| l.is_none_or(|i| i < before));
                dropped += 1;
                continue;
            }
            rules.push(rule);
        }
        for (texture, blocks) in glass::builtin_glass() {
            let Some((rgba, width, height)) = base(&texture) else {
                continue;
            };
            if width % builder.align != 0
                || height % builder.align != 0
                || builder.images.len() + 47 > budget
            {
                dropped += 1;
                continue;
            }
            let tiles = glass::connected_tiles(&rgba, width, height)
                .into_iter()
                .enumerate()
                .map(|(tile, rgba)| {
                    let name = format!("eternal_ctm/glass/{texture}/{tile}");
                    builder.images.push(CtmImage {
                        name: name.clone(),
                        rgba,
                        width,
                        height,
                        like: Some(texture.clone()),
                    });
                    Planned::Image(name)
                })
                .collect();
            rules.push(PlannedRule {
                props: builtin_props(&texture, &blocks),
                tiles,
                builtin: Some((texture, blocks)),
            });
        }
        let emissive = Self::plan_emissive(&mut builder, budget);
        if dropped > 0 {
            tracing::warn!("CTM: {dropped} rules dropped, the atlas is out of sprites");
        }
        Self {
            rules,
            images: builder.images,
            emissive,
        }
    }

    /// The pack's emissive sprites: for each block texture `x`, the pack's
    /// `x` plus the suffix, if it has one.
    fn plan_emissive(builder: &mut Builder<'_>, budget: usize) -> Vec<(usize, String)> {
        let Some(suffix) = builder.inputs.emissive_suffix.clone() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (index, key) in TextureId::all_names().into_iter().enumerate() {
            if key.starts_with("item/")
                || key.starts_with("entity/")
                || key.starts_with("particle/")
                || key.starts_with("eternal_ctm/")
            {
                continue;
            }
            let Some(id) = crate::chunk::atlas::atlas_resource_id(key) else {
                continue;
            };
            let Some(path) = super::emissive::emissive_path(id.path(), &suffix) else {
                continue;
            };
            if builder.images.len() >= budget {
                break;
            }
            let Some(image) = builder.load(id.namespace(), &path) else {
                continue;
            };
            builder.images[image].like = Some(key.to_string());
            found.push((index, builder.images[image].name.clone()));
        }
        if !found.is_empty() {
            tracing::info!("Emissive textures: {} sprites", found.len());
        }
        found
    }

    fn plan_rule(builder: &mut Builder<'_>, props: CtmProperties) -> Option<PlannedRule> {
        if props.tiles.len() < props.method.min_tiles() {
            tracing::warn!(
                "CTM {}: {} tiles, {:?} needs {}",
                props.source,
                props.tiles.len(),
                props.method,
                props.method.min_tiles()
            );
            return None;
        }
        if matches!(props.method, Method::Repeat | Method::OverlayRepeat)
            && (props.width == 0
                || props.height == 0
                || props.tiles.len() < (props.width * props.height) as usize)
        {
            tracing::warn!("CTM {}: repeat needs width x height tiles", props.source);
            return None;
        }
        let mut tiles = builder.plan_tiles(&props)?;
        if props.method == Method::CtmCompact {
            tiles = builder.compact(&props, tiles)?;
        }
        Some(PlannedRule {
            props,
            tiles,
            builtin: None,
        })
    }

    /// The table, with each image's place in the packed atlas.
    pub fn resolve(self, region: &dyn Fn(&str) -> Option<AtlasRegion>) -> CtmTable {
        let names = TextureId::all_names();
        let mut by_key: HashMap<String, Vec<u16>> = HashMap::new();
        for (index, name) in names.iter().enumerate() {
            by_key
                .entry(properties::normalize_texture(name))
                .or_default()
                .push(index as u16);
        }
        let mut texture_rules = vec![Vec::new(); names.len()];
        let block_exempt = names.iter().map(|n| n.ends_with("pane_top")).collect();
        let mut tile_connect = Vec::new();
        let mut block_rules: HashMap<String, Vec<_>> = HashMap::new();
        let mut overlay_blocks: HashMap<String, Vec<_>> = HashMap::new();
        let mut builtin_blocks = HashMap::new();
        let mut rules = Vec::new();
        for planned in self.rules.into_iter().take(usize::from(u16::MAX - 1)) {
            let id = rules.len() as u16;
            let props = planned.props;
            let textures: Vec<u16> = props
                .match_tiles
                .iter()
                .flat_map(|key| by_key.get(key).into_iter().flatten().copied())
                .collect();
            let builtin_textures = planned.builtin.as_ref().map(|(texture, blocks)| {
                for block in blocks {
                    builtin_blocks.insert(block.clone(), id);
                }
                let mut t: Vec<u16> = by_key.get(texture).cloned().unwrap_or_default();
                t.sort_unstable();
                t.into_boxed_slice()
            });
            if builtin_textures.is_none() {
                for &texture in &textures {
                    texture_rules[usize::from(texture)].push(id);
                }
                for m in &props.match_blocks {
                    block_rules
                        .entry(m.block.clone())
                        .or_default()
                        .push((id, m.clone()));
                }
                if props.connect == properties::Connect::Tile {
                    tile_connect.extend(&textures);
                }
            }
            // What triggers an overlay: `connectTiles` and `connectBlocks`,
            // or, with neither, what the rule matches.
            let (connect_keys, connect_blocks) =
                if props.connect_tiles.is_empty() && props.connect_blocks.is_empty() {
                    (&props.match_tiles, &props.match_blocks)
                } else {
                    (&props.connect_tiles, &props.connect_blocks)
                };
            let mut connect_tiles: Vec<u16> = Vec::new();
            if props.method.is_overlay() && builtin_textures.is_none() {
                connect_tiles = connect_keys
                    .iter()
                    .flat_map(|key| by_key.get(key).into_iter().flatten().copied())
                    .collect();
                connect_tiles.sort_unstable();
                connect_tiles.dedup();
                tile_connect.extend(&connect_tiles);
                for m in connect_blocks {
                    overlay_blocks
                        .entry(m.block.clone())
                        .or_default()
                        .push((id, m.clone()));
                }
            }
            let tiles = planned
                .tiles
                .iter()
                .map(|tile| match tile {
                    Planned::Image(name) => region(name).map_or(Tile::Default, Tile::Sprite),
                    Planned::Default => Tile::Default,
                    Planned::Skip => Tile::Skip,
                })
                .collect();
            rules.push(Rule {
                method: props.method,
                tiles,
                faces: props.faces,
                connect: props.connect,
                heights: props.heights.into(),
                cumulative: cumulative_weights(&props.weights, props.tiles.len()),
                random_loops: props.random_loops,
                symmetry: props.symmetry,
                width: props.width,
                height: props.height,
                has_tiles: !props.match_tiles.is_empty(),
                has_blocks: !props.match_blocks.is_empty(),
                builtin_textures,
                biomes: props.biomes.iter().map(|b| b.as_str().into()).collect(),
                connect_tiles: connect_tiles.into(),
                translucent: props.translucent,
                tint: OverlayTint::from_properties(props.tint_index, props.tint_block.as_deref()),
                inner_seams: props.inner_seams,
            });
        }
        tile_connect.sort_unstable();
        tile_connect.dedup();
        let mut emissive = vec![None; names.len()];
        for (index, image) in &self.emissive {
            emissive[*index] = region(image);
        }
        let table = CtmTable::new(
            rules,
            texture_rules,
            block_exempt,
            tile_connect,
            block_rules,
            builtin_blocks,
        )
        .with_extras(overlay_blocks, emissive);
        let (pack, builtin) = table.rule_count();
        if pack > 0 {
            tracing::info!("Connected textures: {pack} resource pack rules, {builtin} built in");
        }
        table
    }
}

/// The built-in rule for one glass texture.
fn builtin_props(texture: &str, blocks: &[String]) -> CtmProperties {
    CtmProperties {
        source: format!("eternal:glass/{texture}"),
        method: Method::Ctm,
        tiles: Vec::new(),
        match_tiles: vec![texture.to_string()],
        match_blocks: blocks
            .iter()
            .map(|block| properties::BlockMatch {
                block: block.clone(),
                properties: Vec::new(),
            })
            .collect(),
        weight: 0,
        faces: properties::ALL_FACES,
        connect: properties::Connect::Block,
        heights: Vec::new(),
        biomes: Vec::new(),
        connect_tiles: Vec::new(),
        connect_blocks: Vec::new(),
        tint_index: -1,
        tint_block: None,
        translucent: false,
        inner_seams: false,
        weights: Vec::new(),
        random_loops: 0,
        symmetry: properties::Symmetry::None,
        width: 0,
        height: 0,
        compact_overrides: Vec::new(),
    }
}

/// Running totals of `weights` over `tiles` tiles: missing weights take the
/// average of those given, or 1 when none are.
fn cumulative_weights(weights: &[u32], tiles: usize) -> Box<[u32]> {
    let given: Vec<u32> = weights.iter().take(tiles).copied().collect();
    let average = if given.is_empty() {
        1
    } else {
        // Summed wide: a pack's huge weights overflowed u32.
        let sum: u64 = given.iter().map(|&w| u64::from(w)).sum();
        (sum / given.len() as u64).clamp(1, u64::from(u32::MAX)) as u32
    };
    let mut total = 0u32;
    (0..tiles)
        .map(|i| {
            total = total.saturating_add(given.get(i).copied().unwrap_or(average));
            total
        })
        .collect()
}

/// For tests: a plan from properties text and images, with no resources.
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub fn plan_from(
    files: &[(&str, &str)],
    images: std::collections::BTreeMap<String, (Vec<u8>, u32, u32)>,
    base: &dyn Fn(&str) -> Option<(Vec<u8>, u32, u32)>,
) -> CtmPlan {
    let mut parsed: Vec<CtmProperties> = files
        .iter()
        .filter_map(|(path, text)| properties::parse("minecraft", path, text))
        .collect();
    parsed.sort_by(|a, b| {
        b.weight
            .cmp(&a.weight)
            .then_with(|| a.source.cmp(&b.source))
    });
    let inputs = CtmInputs::default();
    let read = |_: &ResourceId| None;
    let mut builder = Builder {
        images: Vec::new(),
        loaded: HashMap::new(),
        inputs: &inputs,
        read_texture: &read,
        align: 1,
    };
    for (path, (rgba, width, height)) in images {
        builder.images.push(CtmImage {
            name: format!("eternal_ctm/minecraft/{path}"),
            rgba,
            width,
            height,
            like: None,
        });
        let index = builder.images.len() - 1;
        builder
            .loaded
            .insert(("minecraft".to_string(), path), Some(index));
    }
    let mut rules: Vec<PlannedRule> = parsed
        .into_iter()
        .filter_map(|props| CtmPlan::plan_rule(&mut builder, props))
        .collect();
    for (texture, blocks) in glass::builtin_glass() {
        if let Some((rgba, width, height)) = base(&texture) {
            let tiles = glass::connected_tiles(&rgba, width, height)
                .into_iter()
                .enumerate()
                .map(|(tile, rgba)| {
                    let name = format!("eternal_ctm/glass/{texture}/{tile}");
                    builder.images.push(CtmImage {
                        name: name.clone(),
                        rgba,
                        width,
                        height,
                        like: Some(texture.clone()),
                    });
                    Planned::Image(name)
                })
                .collect();
            rules.push(PlannedRule {
                props: builtin_props(&texture, &blocks),
                tiles,
                builtin: Some((texture, blocks)),
            });
        }
    }
    CtmPlan {
        rules,
        images: builder.images,
        emissive: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn weights_fill_in_with_their_average() {
        assert_eq!(&*cumulative_weights(&[], 3), &[1, 2, 3]);
        assert_eq!(&*cumulative_weights(&[4, 2], 4), &[4, 6, 9, 12]);
        assert_eq!(&*cumulative_weights(&[5, 5, 5], 2), &[5, 10]);
    }

    fn solid(value: u8) -> (Vec<u8>, u32, u32) {
        (vec![value; 4 * 4 * 4], 4, 4)
    }

    #[test]
    fn compact_rules_grow_to_47_tiles() {
        let images: BTreeMap<String, _> = (0..6u8)
            .map(|i| (format!("optifine/ctm/c/{i}.png"), solid(i)))
            .collect();
        let plan = plan_from(
            &[(
                "optifine/ctm/c/stone.properties",
                "method=ctm_compact\ntiles=0-5\nctm.46=5",
            )],
            images,
            &|_| None,
        );
        assert_eq!(plan.rules.len(), 1);
        let tiles = &plan.rules[0].tiles;
        assert_eq!(tiles.len(), 47);
        let name = |t: &Planned| match t {
            Planned::Image(n) => n.clone(),
            _ => panic!(),
        };
        // Whole cases reuse the compact tile; the override wins.
        assert_eq!(
            name(&tiles[0]),
            "eternal_ctm/minecraft/optifine/ctm/c/0.png"
        );
        assert_eq!(
            name(&tiles[26]),
            "eternal_ctm/minecraft/optifine/ctm/c/1.png"
        );
        assert_eq!(
            name(&tiles[46]),
            "eternal_ctm/minecraft/optifine/ctm/c/5.png"
        );
        assert!(name(&tiles[1]).starts_with("eternal_ctm/compact/"));
    }

    #[test]
    fn rules_short_of_tiles_are_dropped() {
        let plan = plan_from(
            &[("optifine/ctm/c/stone.properties", "method=ctm\ntiles=0-3")],
            BTreeMap::new(),
            &|_| None,
        );
        assert!(plan.rules.is_empty());
    }

    #[test]
    fn builtin_glass_makes_47_tiles_per_texture() {
        let plan = plan_from(&[], BTreeMap::new(), &|name| {
            (name == "glass" || name == "red_stained_glass").then(|| solid(255))
        });
        assert_eq!(plan.rules.len(), 2);
        assert_eq!(plan.images.len(), 94);
        assert!(plan.images.iter().all(|i| i.like.is_some()));
    }
}
