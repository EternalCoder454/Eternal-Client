//! Eternal: custom item textures, OptiFine's (and MCPatcher's) documented
//! `optifine/cit/**/*.properties` format, in our own code. A rule names the
//! items it applies to, what the stack must look like (damage, stack size,
//! enchantments, name, NBT-style data, hand) and the texture or model to draw
//! instead.
//!
//! Everything is found and parsed as resources load. A rule's textures and
//! models bake like any other item model: each (rule, item) pair gets a
//! generated item definition `eternal:cit/<rule>/<item>` that copies the
//! item's own definition with its models swapped for generated ones, and
//! [`BlockRenderAssets::resolve_item`] picks that definition when a stack
//! matches a rule. The rule's textures join the block atlas under
//! `eternal:cit/<namespace>/<path>`. Armor and elytra rules become generated
//! equipment assets `eternal:cit/<rule>` in the entity renderer.
//!
//! Without a pack that has CIT files nothing here runs.
//!
//! [`BlockRenderAssets::resolve_item`]: crate::render_assets::BlockRenderAssets::resolve_item

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use eternal_models::optifine_entity::properties::{Properties, parse_ranges};
use eternal_resources::managers::ResourceManager;
use eternal_resources::{ResourceContent, ResourceId};
use pomme_item::ItemStackData;
use pomme_item::components::{
    CustomData, CustomName, Damage, Enchantments, ItemName, Lore, MaxDamage, StoredEnchantments,
};
use pomme_registry::Registry;
use pomme_registry::builtin::ItemKind;
use regex::Regex;
use serde_json::{Value, json};
use simdnbt::owned::NbtTag;

use crate::item_model::{DisplayContext, ItemContext};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Settings > Quality's "Custom Item Textures".
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The synced enchantment registry's names by protocol id, for rules that name
/// enchantments.
static ENCHANTMENT_NAMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn set_enchantment_names(names: Vec<String>) {
    if let Ok(mut guard) = ENCHANTMENT_NAMES.write() {
        *guard = names;
    }
}

/// The rules the entity renderer matches armor and elytra against.
static ARMOR_RULES: RwLock<Option<Arc<CitRules>>> = RwLock::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleKind {
    Item,
    Armor,
    Elytra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    Any,
    Main,
    Off,
}

/// A string condition: `pattern:` (`*` and `?`), `ipattern:`, `regex:`,
/// `iregex:`, or the text itself. Always matches the whole value.
#[derive(Clone, Debug)]
pub struct StrMatch(Regex);

impl StrMatch {
    pub fn parse(value: &str) -> Option<Self> {
        let (insensitive, body, glob) = if let Some(v) = value.strip_prefix("ipattern:") {
            (true, v, true)
        } else if let Some(v) = value.strip_prefix("pattern:") {
            (false, v, true)
        } else if let Some(v) = value.strip_prefix("iregex:") {
            (true, v, false)
        } else if let Some(v) = value.strip_prefix("regex:") {
            (false, v, false)
        } else {
            (false, value, true)
        };
        let literal = !value.starts_with("pattern:")
            && !value.starts_with("ipattern:")
            && !value.starts_with("regex:")
            && !value.starts_with("iregex:");
        let body = if literal {
            regex::escape(body)
        } else if glob {
            let mut out = String::new();
            for c in body.chars() {
                match c {
                    '*' => out.push_str(".*"),
                    '?' => out.push('.'),
                    c => out.push_str(&regex::escape(&c.to_string())),
                }
            }
            out
        } else {
            body.to_owned()
        };
        let flags = if insensitive { "(?is)" } else { "(?s)" };
        Regex::new(&format!("{flags}^(?:{body})$")).ok().map(Self)
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.0.is_match(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DamageRange {
    lo: i64,
    hi: i64,
    percent: bool,
}

fn parse_damage(value: &str) -> Vec<DamageRange> {
    value
        .split([' ', ','])
        .filter(|t| !t.is_empty())
        .flat_map(|token| {
            let percent = token.contains('%');
            parse_ranges(&token.replace('%', ""))
                .into_iter()
                .map(move |(lo, hi)| DamageRange { lo, hi, percent })
        })
        .collect()
}

fn in_ranges(ranges: &[(i64, i64)], value: i64) -> bool {
    ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&value))
}

#[derive(Clone, Debug)]
struct NbtCond {
    /// The path after `nbt.`.
    path: String,
    matcher: StrMatch,
}

#[derive(Clone, Debug)]
pub struct Conditions {
    damage: Vec<DamageRange>,
    damage_mask: i64,
    stack_size: Vec<(i64, i64)>,
    enchantment_ids: Vec<String>,
    enchantment_levels: Vec<(i64, i64)>,
    nbt: Vec<NbtCond>,
    hand: Hand,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            damage: Vec::new(),
            damage_mask: -1,
            stack_size: Vec::new(),
            enchantment_ids: Vec::new(),
            enchantment_levels: Vec::new(),
            nbt: Vec::new(),
            hand: Hand::Any,
        }
    }
}

/// What a rule matches a stack against, read off the stack once.
pub struct StackView<'a> {
    stack: &'a ItemStackData,
}

/// Eternal: how a name reads as plain text: the client's language and key
/// bindings, which it sets at start ([`set_plain_text`]); untranslated keys
/// until then.
static PLAIN_TEXT: std::sync::OnceLock<fn(&pomme_text::Component) -> String> =
    std::sync::OnceLock::new();

/// Sets how rules read a stack's name as plain text.
pub fn set_plain_text(plain_text: fn(&pomme_text::Component) -> String) {
    let _ = PLAIN_TEXT.set(plain_text);
}

/// Text with translation keys and key binds left as they are.
struct Untranslated;

impl pomme_text::Resolver for Untranslated {
    fn translate(&self, _key: &str) -> Option<&str> {
        None
    }

    fn keybind<'a>(&self, key: &'a str) -> std::borrow::Cow<'a, str> {
        std::borrow::Cow::Borrowed(key)
    }
}

fn plain(text: &pomme_item::components::Text) -> Option<String> {
    Some(plain_text(&text.component()?))
}

/// A component's text in the client's language once it set the hook
/// ([`set_plain_text`]); translation keys and key binds as they are before.
pub fn plain_text(component: &pomme_text::Component) -> String {
    match PLAIN_TEXT.get() {
        Some(plain_text) => plain_text(component),
        None => component.plain_text_with(&Untranslated),
    }
}

fn tag_strings(tag: &NbtTag, out: &mut Vec<String>) {
    match tag {
        NbtTag::Byte(v) => out.push(v.to_string()),
        NbtTag::Short(v) => out.push(v.to_string()),
        NbtTag::Int(v) => out.push(v.to_string()),
        NbtTag::Long(v) => out.push(v.to_string()),
        NbtTag::Float(v) => out.push(v.to_string()),
        NbtTag::Double(v) => out.push(v.to_string()),
        NbtTag::String(s) => out.push(s.to_str().into_owned()),
        NbtTag::List(list) => {
            for item in list.as_nbt_tags() {
                tag_strings(&item, out);
            }
        }
        _ => {}
    }
}

/// The values at `path` below `tag`; lists are searched element by element,
/// or by index when the segment is a number.
fn walk(tag: &NbtTag, path: &[&str], out: &mut Vec<String>) {
    let Some((first, rest)) = path.split_first() else {
        tag_strings(tag, out);
        return;
    };
    match tag {
        NbtTag::Compound(compound) => {
            if let Some(child) = compound.get(first) {
                walk(child, rest, out);
            }
        }
        NbtTag::List(list) => {
            let items = list.as_nbt_tags();
            if let Ok(index) = first.parse::<usize>() {
                if let Some(item) = items.get(index) {
                    walk(item, rest, out);
                }
            } else {
                for item in &items {
                    walk(item, path, out);
                }
            }
        }
        _ => {}
    }
}

impl StackView<'_> {
    /// The strings the NBT path `path` (as a rule writes it after `nbt.`)
    /// holds on this stack.
    fn nbt_values(&self, path: &str) -> Vec<String> {
        let mut out = Vec::new();
        match path {
            "display.Name" => {
                let name = self
                    .stack
                    .component::<CustomName>()
                    .and_then(|n| plain(&n.name))
                    .or_else(|| {
                        self.stack
                            .component::<ItemName>()
                            .and_then(|n| plain(&n.name))
                    });
                out.extend(name);
            }
            "display.Lore" => {
                if let Some(lore) = self.stack.component::<Lore>() {
                    out.extend(lore.lines.iter().filter_map(plain));
                }
            }
            _ => {
                let Some(data) = self
                    .stack
                    .component::<CustomData>()
                    .and_then(|d| d.nbt.compound())
                else {
                    return out;
                };
                let root = NbtTag::Compound(data);
                let segments: Vec<&str> = path.split('.').collect();
                walk(&root, &segments, &mut out);
                // Hypixel's items keep their data in `ExtraAttributes` in the
                // old format and straight in `custom_data` in the new one.
                if out.is_empty() && matches!(segments.first(), Some(&("ExtraAttributes" | "tag")))
                {
                    walk(&root, &segments[1..], &mut out);
                }
            }
        }
        out
    }

    fn damage(&self) -> Option<(i64, i64)> {
        let damage = self.stack.component::<Damage>().map_or(0, |d| d.amount);
        let max = self.stack.component::<MaxDamage>().map(|d| d.amount)?;
        Some((i64::from(damage), i64::from(max)))
    }

    fn enchantments(&self) -> Vec<(String, i64)> {
        let names = ENCHANTMENT_NAMES.read().ok();
        let name = |id: u32| -> String {
            names
                .as_ref()
                .and_then(|n| n.get(id as usize))
                .cloned()
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        let mut push = |levels: &[(pomme_registry::data::Enchantment, i32)]| {
            for (enchantment, level) in levels {
                out.push((name(enchantment.to_u32()), i64::from(*level)));
            }
        };
        if let Some(e) = self.stack.component::<Enchantments>() {
            push(&e.levels);
        }
        if let Some(e) = self.stack.component::<StoredEnchantments>() {
            push(&e.levels);
        }
        out
    }
}

impl Conditions {
    fn is_match(&self, stack: &ItemStackData, context: &ItemContext) -> bool {
        match self.hand {
            Hand::Any => {}
            hand => {
                let right_handed = context.holder.is_none_or(|h| h.right_handed);
                let (main, off) = if right_handed {
                    (
                        [
                            DisplayContext::FirstPersonRightHand,
                            DisplayContext::ThirdPersonRightHand,
                        ],
                        [
                            DisplayContext::FirstPersonLeftHand,
                            DisplayContext::ThirdPersonLeftHand,
                        ],
                    )
                } else {
                    (
                        [
                            DisplayContext::FirstPersonLeftHand,
                            DisplayContext::ThirdPersonLeftHand,
                        ],
                        [
                            DisplayContext::FirstPersonRightHand,
                            DisplayContext::ThirdPersonRightHand,
                        ],
                    )
                };
                let wanted = if hand == Hand::Main { main } else { off };
                if !wanted.contains(&context.display) {
                    return false;
                }
            }
        }
        if !self.stack_size.is_empty() && !in_ranges(&self.stack_size, i64::from(stack.count)) {
            return false;
        }
        let view = StackView { stack };
        if !self.damage.is_empty() {
            let Some((damage, max)) = view.damage() else {
                return false;
            };
            let ok = self.damage.iter().any(|range| {
                if range.percent {
                    let percent = if max > 0 { damage * 100 / max } else { 0 };
                    (range.lo..=range.hi).contains(&percent)
                } else {
                    (range.lo..=range.hi).contains(&(damage & self.damage_mask))
                }
            });
            if !ok {
                return false;
            }
        }
        if !self.enchantment_ids.is_empty() || !self.enchantment_levels.is_empty() {
            let found = view.enchantments();
            let ok = found.iter().any(|(name, level)| {
                (self.enchantment_ids.is_empty() || self.enchantment_ids.contains(name))
                    && (self.enchantment_levels.is_empty()
                        || in_ranges(&self.enchantment_levels, *level))
            });
            if !ok {
                return false;
            }
        }
        self.nbt.iter().all(|cond| {
            view.nbt_values(&cond.path)
                .iter()
                .any(|value| cond.matcher.is_match(value))
        })
    }
}

#[derive(Clone, Debug, Default)]
struct Outputs {
    /// The `texture` sprite key (`eternal:cit/...` or a vanilla one).
    texture: Option<String>,
    /// `texture.<name>`: sprite keys by name.
    layers: Vec<(String, String)>,
    /// The pack's `model`, as its resource id.
    model: Option<(String, String)>,
    /// Armor and elytra: texture files by `texture.<name>`.
    files: Vec<(String, ResourceId)>,
}

#[derive(Clone, Debug)]
pub struct CitRule {
    kind: RuleKind,
    items: Vec<ItemKind>,
    cond: Conditions,
    weight: i32,
    /// The file's path, which breaks weight ties.
    name: String,
    out: Outputs,
}

/// The CIT files of a pack: `ns:path` of each `.properties`, `.png` and
/// `.json` under `optifine/cit` and `mcpatcher/cit`.
pub type PackFiles = HashSet<String>;

fn resolve_file(
    ns: &str,
    dir: &str,
    value: &str,
    ext: &str,
    files: &PackFiles,
) -> Option<(String, String)> {
    let (ns, value) = match value.split_once(':') {
        Some((ns, rest)) => (ns, rest),
        None => (ns, value),
    };
    let mut path = if let Some(rest) = value.strip_prefix("./") {
        format!("{dir}/{rest}")
    } else if let Some(rest) = value.strip_prefix("~/") {
        format!("optifine/{rest}")
    } else if value.starts_with("optifine/")
        || value.starts_with("mcpatcher/")
        || value.starts_with("textures/")
    {
        value.to_owned()
    } else {
        format!("{dir}/{value}")
    };
    if !path.ends_with(&format!(".{ext}")) {
        path.push('.');
        path.push_str(ext);
    }
    files
        .contains(&format!("{ns}:{path}"))
        .then(|| (ns.to_owned(), path))
}

/// The block-atlas key of a pack texture.
pub fn sprite_key(ns: &str, path: &str) -> String {
    format!(
        "eternal:cit/{ns}/{}",
        path.strip_suffix(".png").unwrap_or(path)
    )
}

/// `value` as a texture the atlas knows: a pack file, else a vanilla one.
fn texture_key(ns: &str, dir: &str, value: &str, files: &PackFiles) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some((ns, path)) = resolve_file(ns, dir, value, "png", files) {
        return Some(sprite_key(&ns, &path));
    }
    let value = value.strip_suffix(".png").unwrap_or(value);
    let (ns, path) = value.split_once(':').unwrap_or(("minecraft", value));
    let path = path.strip_prefix("textures/").unwrap_or(path);
    let path = if path.contains('/') {
        path.to_owned()
    } else {
        format!("item/{path}")
    };
    Some(format!("{ns}:{path}"))
}

fn parse_items(value: &str) -> Vec<ItemKind> {
    value
        .split_whitespace()
        .filter_map(|token| {
            let token = token.strip_prefix("minecraft:").unwrap_or(token);
            if token.contains(':') {
                return None;
            }
            token.parse::<ItemKind>().ok()
        })
        .collect()
}

/// Parses one `.properties` file at `ns:path`; `None` when it can't make a
/// rule (the reason is logged).
pub fn parse_rule(ns: &str, path: &str, text: &str, files: &PackFiles) -> Option<CitRule> {
    let props = Properties::parse(text);
    let get = |key: &str| props.get(key).map(str::trim);
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = file.strip_suffix(".properties").unwrap_or(file);

    let kind = match get("type").unwrap_or("item") {
        "item" => RuleKind::Item,
        "armor" => RuleKind::Armor,
        "elytra" => RuleKind::Elytra,
        other => {
            // `enchantment` is a glint overlay, not drawn.
            tracing::debug!("CIT {ns}:{path}: type {other} isn't supported");
            return None;
        }
    };
    let mut items = get("items")
        .or_else(|| get("matchItems"))
        .map(parse_items)
        .unwrap_or_default();
    if items.is_empty() && kind == RuleKind::Elytra {
        items.push(ItemKind::Elytra);
    }
    if items.is_empty() && get("items").is_none() && get("matchItems").is_none() {
        items.extend(stem.parse::<ItemKind>().ok());
    }
    if items.is_empty() {
        tracing::warn!("CIT {ns}:{path}: names no item");
        return None;
    }

    let mut cond = Conditions::default();
    if let Some(v) = get("damage") {
        cond.damage = parse_damage(v);
    }
    if let Some(v) = get("damageMask") {
        cond.damage_mask = v.parse().unwrap_or(-1);
    }
    if let Some(v) = get("stackSize") {
        cond.stack_size = parse_ranges(v);
    }
    if let Some(v) = get("enchantmentIDs") {
        cond.enchantment_ids = v
            .split_whitespace()
            .map(|id| {
                if id.contains(':') {
                    id.to_owned()
                } else {
                    format!("minecraft:{id}")
                }
            })
            .collect();
    }
    if let Some(v) = get("enchantmentLevels") {
        cond.enchantment_levels = parse_ranges(v);
    }
    cond.hand = match get("hand") {
        Some("main") => Hand::Main,
        Some("off" | "off_hand" | "offhand") => Hand::Off,
        _ => Hand::Any,
    };
    for (key, value) in props.iter() {
        let Some(nbt_path) = key.strip_prefix("nbt.") else {
            continue;
        };
        match StrMatch::parse(value.trim()) {
            Some(matcher) => cond.nbt.push(NbtCond {
                path: nbt_path.to_owned(),
                matcher,
            }),
            None => {
                tracing::warn!("CIT {ns}:{path}: bad pattern for {key}");
                return None;
            }
        }
    }
    let weight = get("weight").and_then(|w| w.parse().ok()).unwrap_or(0);

    let mut out = Outputs::default();
    match kind {
        RuleKind::Item => {
            out.texture = get("texture")
                .and_then(|t| texture_key(ns, dir, t, files))
                .or_else(|| {
                    files
                        .contains(&format!("{ns}:{dir}/{stem}.png"))
                        .then(|| sprite_key(ns, &format!("{dir}/{stem}")))
                });
            for (key, value) in props.iter() {
                if let Some(name) = key.strip_prefix("texture.")
                    && let Some(tex) = texture_key(ns, dir, value, files)
                {
                    out.layers.push((name.to_owned(), tex));
                }
            }
            out.model = get("model").and_then(|m| resolve_file(ns, dir, m, "json", files));
            if out.texture.is_none() && out.layers.is_empty() && out.model.is_none() {
                tracing::warn!("CIT {ns}:{path}: no texture or model");
                return None;
            }
        }
        RuleKind::Armor | RuleKind::Elytra => {
            let mut file = |name: String, value: &str| {
                if let Some((fns, fpath)) = resolve_file(ns, dir, value, "png", files)
                    && let Ok(id) = ResourceId::from_parts(&fns, &fpath)
                {
                    out.files.push((name, id));
                }
            };
            if let Some(t) = get("texture") {
                file(String::new(), t);
            }
            for (key, value) in props.iter() {
                if let Some(name) = key.strip_prefix("texture.") {
                    file(name.to_owned(), value);
                }
            }
            if out.files.is_empty() {
                tracing::warn!("CIT {ns}:{path}: no texture");
                return None;
            }
        }
    }
    Some(CitRule {
        kind,
        items,
        cond,
        weight,
        name: format!("{ns}:{path}"),
        out,
    })
}

#[derive(Default)]
pub struct CitRules {
    rules: Vec<CitRule>,
    /// Rule indices per item, best first.
    by_item: HashMap<ItemKind, Vec<usize>>,
}

/// What a generated armor or elytra equipment asset draws with.
pub struct ArmorAssetSpec {
    pub id: String,
    /// The item's own equipment asset, which supplies the layers the rule
    /// doesn't replace.
    pub base: Option<String>,
    pub humanoid: Vec<ResourceId>,
    pub leggings: Vec<ResourceId>,
    pub wings: Vec<ResourceId>,
}

/// Generated item definitions and models.
#[derive(Default)]
pub struct Synth {
    pub models: Vec<(ResourceId, Vec<u8>)>,
    pub items: Vec<(ResourceId, Vec<u8>)>,
}

fn item_path(kind: ItemKind) -> &'static str {
    let id = kind.to_str();
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// The generated item definition for `rule` on `kind`.
fn definition_name(rule: usize, kind: ItemKind) -> String {
    format!("eternal:cit/{rule}/{}", item_path(kind))
}

impl CitRules {
    pub fn from_rules(mut rules: Vec<CitRule>) -> Self {
        // Heaviest first; the file name breaks ties.
        rules.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.name.cmp(&b.name)));
        let mut by_item: HashMap<ItemKind, Vec<usize>> = HashMap::new();
        for (index, rule) in rules.iter().enumerate() {
            for &item in &rule.items {
                by_item.entry(item).or_default().push(index);
            }
        }
        Self { rules, by_item }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    fn best(&self, stack: &ItemStackData, context: &ItemContext, armor: bool) -> Option<usize> {
        self.by_item.get(&stack.kind)?.iter().copied().find(|&i| {
            let rule = &self.rules[i];
            (rule.kind == RuleKind::Item) != armor && rule.cond.is_match(stack, context)
        })
    }

    /// The generated item definition `stack` draws with in `context`.
    pub fn item_definition(&self, stack: &ItemStackData, context: &ItemContext) -> Option<String> {
        if self.rules.is_empty() || !enabled() {
            return None;
        }
        let rule = self.best(stack, context, false)?;
        Some(definition_name(rule, stack.kind))
    }

    /// The generated equipment asset `stack` is worn as.
    pub fn armor_asset(&self, stack: &ItemStackData) -> Option<String> {
        if self.rules.is_empty() || !enabled() {
            return None;
        }
        let rule = self.best(stack, &ItemContext::default(), true)?;
        Some(format!("eternal:cit/{rule}"))
    }

    /// The generated equipment assets for `defaults`' equipment asset ids.
    pub fn armor_assets(
        &self,
        base_of: impl Fn(ItemKind) -> Option<String>,
    ) -> Vec<ArmorAssetSpec> {
        let mut specs = Vec::new();
        for (index, rule) in self.rules.iter().enumerate() {
            if rule.kind == RuleKind::Item {
                continue;
            }
            let mut spec = ArmorAssetSpec {
                id: format!("eternal:cit/{index}"),
                base: rule.items.first().and_then(|&k| base_of(k)),
                humanoid: Vec::new(),
                leggings: Vec::new(),
                wings: Vec::new(),
            };
            for (name, id) in &rule.out.files {
                if rule.kind == RuleKind::Elytra {
                    spec.wings.push(id.clone());
                } else if name.is_empty() {
                    spec.humanoid.push(id.clone());
                    spec.leggings.push(id.clone());
                } else if name.contains("layer_2") {
                    spec.leggings.push(id.clone());
                } else {
                    spec.humanoid.push(id.clone());
                }
            }
            specs.push(spec);
        }
        specs
    }

    /// Generated models and item definitions: each item rule's base model with
    /// its textures replaced, or the pack's own model.
    pub fn synthesize(&self, resources: &dyn ResourceManager) -> Synth {
        let mut synth = Synth::default();
        let mut pack_models: HashSet<String> = HashSet::new();
        for (index, rule) in self.rules.iter().enumerate() {
            if rule.kind != RuleKind::Item {
                continue;
            }
            for &kind in &rule.items {
                let name = item_path(kind);
                let Ok(def_id) = ResourceId::from_parts("minecraft", &format!("items/{name}.json"))
                else {
                    continue;
                };
                let Some(text) = read_text(resources, &def_id) else {
                    continue;
                };
                let Ok(mut definition) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let mut count = 0;
                let mut models = Vec::new();
                swap_models(&mut definition, &mut |original: &str| {
                    if let Some((ns, path)) = &rule.out.model {
                        let id =
                            format!("eternal:cit_model/{ns}/{}", path.trim_end_matches(".json"));
                        if pack_models.insert(id.clone())
                            && let Some(json) = pack_model(resources, ns, path)
                        {
                            models.push((format!("{id}.json"), json));
                        }
                        return id;
                    }
                    count += 1;
                    let id = format!("eternal:cit/{index}/{name}/{count}");
                    models.push((format!("{id}.json"), wrapper(original, &rule.out)));
                    id
                });
                if count == 0 && rule.out.model.is_none() {
                    continue;
                }
                for (id, json) in models {
                    if let Some((namespace, path)) = id.split_once(':')
                        && let Ok(rid) =
                            ResourceId::from_parts(namespace, &format!("models/{path}"))
                    {
                        synth.models.push((rid, json.into_bytes()));
                    }
                }
                if let Ok(rid) =
                    ResourceId::from_parts("eternal", &format!("items/cit/{index}/{name}.json"))
                {
                    synth.items.push((rid, definition.to_string().into_bytes()));
                }
            }
        }
        synth
    }
}

/// Replaces each plain model reference in an item definition.
fn swap_models(value: &mut Value, swap: &mut dyn FnMut(&str) -> String) {
    match value {
        Value::Object(map) => {
            let is_model = matches!(
                map.get("type").and_then(Value::as_str),
                Some("minecraft:model" | "model")
            );
            if is_model && let Some(Value::String(model)) = map.get_mut("model") {
                *model = swap(model);
            }
            for child in map.values_mut() {
                swap_models(child, swap);
            }
        }
        Value::Array(items) => {
            for child in items {
                swap_models(child, swap);
            }
        }
        _ => {}
    }
}

/// A model that is `original` with the rule's textures.
fn wrapper(original: &str, out: &Outputs) -> String {
    let leaf = original.rsplit('/').next().unwrap_or(original);
    let mut textures = serde_json::Map::new();
    let named = out.layers.iter().find(|(name, _)| name == leaf);
    if let Some((_, tex)) = named {
        textures.insert("layer0".into(), json!(tex));
    } else {
        if let Some(tex) = &out.texture {
            textures.insert("layer0".into(), json!(tex));
        }
        for (name, tex) in &out.layers {
            textures.insert(name.clone(), json!(tex));
        }
    }
    json!({ "parent": original, "textures": textures }).to_string()
}

/// The pack's own model, its relative textures made the atlas's.
fn pack_model(resources: &dyn ResourceManager, ns: &str, path: &str) -> Option<String> {
    let id = ResourceId::from_parts(ns, path).ok()?;
    let mut json: Value = serde_json::from_str(&read_text(resources, &id)?).ok()?;
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    if let Some(Value::Object(textures)) = json.get_mut("textures") {
        for value in textures.values_mut() {
            let Value::String(text) = value else { continue };
            if text.starts_with('#') {
                continue;
            }
            // Pack textures are found through the atlas under their
            // generated keys; a vanilla reference stays as it is.
            let relative = text.starts_with("./") || !text.contains([':', '/']);
            if relative || text.starts_with("optifine/") || text.starts_with("mcpatcher/") {
                let rel = text.strip_prefix("./").unwrap_or(text);
                let full = if relative {
                    format!("{dir}/{rel}")
                } else {
                    rel.to_owned()
                };
                *text = sprite_key(ns, &full);
            }
        }
    }
    Some(json.to_string())
}

fn read_text(resources: &dyn ResourceManager, id: &ResourceId) -> Option<String> {
    let bytes = resources
        .get_resource(id)
        .ok()??
        .content()
        .read_all()
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// Reads every CIT rule of the pack.
pub fn load(resources: &dyn ResourceManager) -> Arc<CitRules> {
    let mut found: BTreeMap<ResourceId, _> = BTreeMap::new();
    for dir in ["optifine/cit", "mcpatcher/cit"] {
        if let Ok(listed) = resources.list_resources(dir, &|id| {
            let path = id.path();
            path.ends_with(".properties") || path.ends_with(".png") || path.ends_with(".json")
        }) {
            found.extend(listed);
        }
    }
    if found.is_empty() {
        return Arc::default();
    }
    let files: PackFiles = found
        .keys()
        .map(|id| format!("{}:{}", id.namespace(), id.path()))
        .collect();
    let mut rules = Vec::new();
    for (id, resource) in &found {
        if !id.path().ends_with(".properties") {
            continue;
        }
        let Some(text) = resource
            .content()
            .read_all()
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
        else {
            continue;
        };
        rules.extend(parse_rule(id.namespace(), id.path(), &text, &files));
    }
    tracing::info!("Custom item textures: {} rules", rules.len());
    Arc::new(CitRules::from_rules(rules))
}

/// The pack's CIT textures under their atlas ids (`eternal:textures/cit/...`),
/// with their content and `.mcmeta`.
pub fn sprites(
    resources: &dyn ResourceManager,
) -> Vec<(ResourceId, ResourceContent, Option<ResourceContent>)> {
    let mut out = Vec::new();
    for dir in ["optifine/cit", "mcpatcher/cit"] {
        let Ok(listed) = resources.list_resources(dir, &|id| id.path().ends_with(".png")) else {
            continue;
        };
        for (id, resource) in listed {
            let key = sprite_key(id.namespace(), id.path());
            let Some(path) = key.strip_prefix("eternal:") else {
                continue;
            };
            if let Ok(rid) = ResourceId::from_parts("eternal", &format!("textures/{path}.png")) {
                out.push((rid, resource.content().clone(), resource.metadata()));
            }
        }
    }
    out
}

/// Loads the rules for the entity renderer's armor and elytra textures and
/// returns the generated equipment assets.
pub fn load_armor(
    resources: &dyn ResourceManager,
    base_of: impl Fn(ItemKind) -> Option<String>,
) -> Vec<ArmorAssetSpec> {
    let rules = load(resources);
    let specs = rules.armor_assets(base_of);
    if let Ok(mut guard) = ARMOR_RULES.write() {
        *guard = Some(rules);
    }
    specs
}

/// The generated equipment asset a worn `stack` uses, if a rule matches.
pub fn armor_asset_for(stack: &ItemStackData) -> Option<String> {
    ARMOR_RULES.read().ok()?.as_ref()?.armor_asset(stack)
}

#[cfg(test)]
mod tests {
    use pomme_item::components::{CustomName, Text};

    use super::*;

    fn files(list: &[&str]) -> PackFiles {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn named(item: ItemKind, name: &str) -> ItemStackData {
        ItemStackData::new(item, 1).with(&CustomName {
            name: Text::literal(name),
        })
    }

    fn rule(text: &str) -> CitRule {
        parse_rule(
            "minecraft",
            "optifine/cit/a/test.properties",
            text,
            &files(&["minecraft:optifine/cit/a/test.png"]),
        )
        .unwrap()
    }

    fn hit(rule: &CitRule, stack: &ItemStackData) -> bool {
        rule.cond.is_match(stack, &ItemContext::default())
    }

    #[test]
    fn patterns_match_the_whole_text() {
        let glob = StrMatch::parse("pattern:*Sword?").unwrap();
        assert!(glob.is_match("Flaming Sword!"));
        assert!(!glob.is_match("Flaming Sword!!"));
        assert!(!glob.is_match("flaming sword!"));
        assert!(
            StrMatch::parse("ipattern:*sword*")
                .unwrap()
                .is_match("A SWORD.")
        );
        let re = StrMatch::parse("regex:Dinner(bone|x)").unwrap();
        assert!(re.is_match("Dinnerbone") && !re.is_match("Dinnerbones"));
        assert!(StrMatch::parse("iregex:a+b").unwrap().is_match("AAB"));
        let literal = StrMatch::parse("a.b").unwrap();
        assert!(literal.is_match("a.b") && !literal.is_match("axb"));
    }

    #[test]
    fn names_map_to_custom_name_and_item_name() {
        let r = rule("items=diamond_sword\ntexture=test\nnbt.display.Name=ipattern:*fire*");
        assert!(hit(&r, &named(ItemKind::DiamondSword, "Fire Blade")));
        assert!(!hit(&r, &named(ItemKind::DiamondSword, "Ice Blade")));
        assert!(!hit(&r, &ItemStackData::new(ItemKind::DiamondSword, 1)));
    }

    #[test]
    fn damage_ranges_percentages_and_masks() {
        let stack = |damage| {
            ItemStackData::new(ItemKind::DiamondPickaxe, 1).with(&Damage { amount: damage })
        };
        // Diamond tools last 1561 uses.
        let r = rule("items=diamond_pickaxe\ntexture=test\ndamage=100-200");
        assert!(hit(&r, &stack(150)) && !hit(&r, &stack(99)) && !hit(&r, &stack(201)));
        let r = rule("items=diamond_pickaxe\ntexture=test\ndamage=50%-100%");
        assert!(hit(&r, &stack(1000)) && !hit(&r, &stack(100)));
        let r = rule("items=diamond_pickaxe\ntexture=test\ndamage=1\ndamageMask=1");
        assert!(hit(&r, &stack(3)) && !hit(&r, &stack(4)));
        let r = rule("items=diamond_pickaxe\ntexture=test\ndamage=0");
        assert!(hit(&r, &stack(0)));
    }

    #[test]
    fn stack_size_ranges() {
        let r = rule("items=stick\ntexture=test\nstackSize=2-4 10");
        let of = |n| ItemStackData::new(ItemKind::Stick, n);
        assert!(hit(&r, &of(3)) && hit(&r, &of(10)));
        assert!(!hit(&r, &of(1)) && !hit(&r, &of(5)));
    }

    #[test]
    fn enchantments_by_name_and_level() {
        set_enchantment_names(vec![
            "minecraft:sharpness".into(),
            "minecraft:mending".into(),
        ]);
        let book = |id: u32, level| {
            ItemStackData::new(ItemKind::EnchantedBook, 1).with(&StoredEnchantments {
                levels: vec![(pomme_registry::DataRegistry::new_raw(id), level)],
            })
        };
        let r = rule(
            "items=enchanted_book\ntexture=test\nenchantmentIDs=minecraft:mending\nenchantmentLevels=1",
        );
        assert!(hit(&r, &book(1, 1)));
        assert!(!hit(&r, &book(0, 1)) && !hit(&r, &book(1, 2)));
        let any = rule("items=enchanted_book\ntexture=test\nenchantmentLevels=3-");
        assert!(hit(&any, &book(0, 5)) && !hit(&any, &book(0, 2)));
    }

    #[test]
    fn custom_data_paths_include_the_extra_attributes_form() {
        let mut compound = simdnbt::owned::NbtCompound::new();
        compound.insert("id", NbtTag::String("ASPECT_OF_THE_END".into()));
        let stack = ItemStackData::new(ItemKind::IronSword, 1).with(&CustomData {
            nbt: pomme_item::components::Nbt::new(&NbtTag::Compound(compound)),
        });
        let r = rule("items=iron_sword\ntexture=test\nnbt.ExtraAttributes.id=ASPECT_OF_THE_END");
        assert!(hit(&r, &stack));
        let r = rule("items=iron_sword\ntexture=test\nnbt.id=pattern:ASPECT*");
        assert!(hit(&r, &stack));
        let r = rule("items=iron_sword\ntexture=test\nnbt.id=OTHER");
        assert!(!hit(&r, &stack));
    }

    #[test]
    fn hand_restricts_to_hand_contexts() {
        let r = rule("items=stick\ntexture=test\nhand=off");
        let stick = ItemStackData::new(ItemKind::Stick, 1);
        let ctx = |display| ItemContext::new(display, None);
        assert!(
            r.cond
                .is_match(&stick, &ctx(DisplayContext::FirstPersonLeftHand))
        );
        assert!(
            !r.cond
                .is_match(&stick, &ctx(DisplayContext::FirstPersonRightHand))
        );
        assert!(!r.cond.is_match(&stick, &ctx(DisplayContext::Gui)));
    }

    #[test]
    fn heavier_rules_win_and_ties_follow_file_order() {
        let mut a = rule("items=stick\ntexture=test\nweight=1");
        a.name = "b".into();
        let mut b = rule("items=stick\ntexture=test\nweight=5");
        b.name = "z".into();
        let mut c = rule("items=stick\ntexture=test\nweight=5");
        c.name = "y".into();
        let rules = CitRules::from_rules(vec![a, b, c]);
        let best = rules
            .best(
                &ItemStackData::new(ItemKind::Stick, 1),
                &ItemContext::default(),
                false,
            )
            .unwrap();
        assert_eq!(rules.rules[best].name, "y");
        assert_eq!(
            rules.item_definition(
                &ItemStackData::new(ItemKind::Stick, 1),
                &ItemContext::default()
            ),
            Some("eternal:cit/0/stick".to_owned())
        );
    }

    #[test]
    fn textures_resolve_relative_to_the_rule_or_fall_back_to_vanilla() {
        let f = files(&[
            "minecraft:optifine/cit/a/blade.png",
            "pack:optifine/cit/x.png",
        ]);
        let key = |v| texture_key("minecraft", "optifine/cit/a", v, &f);
        assert_eq!(
            key("blade").as_deref(),
            Some("eternal:cit/minecraft/optifine/cit/a/blade")
        );
        assert_eq!(
            key("./blade.png").as_deref(),
            Some("eternal:cit/minecraft/optifine/cit/a/blade")
        );
        assert_eq!(
            key("pack:optifine/cit/x").as_deref(),
            Some("eternal:cit/pack/optifine/cit/x")
        );
        assert_eq!(
            key("textures/item/stick").as_deref(),
            Some("minecraft:item/stick")
        );
        assert_eq!(key("stick").as_deref(), Some("minecraft:item/stick"));
    }

    #[test]
    fn the_rule_texture_defaults_to_the_file_next_to_it() {
        let r = parse_rule(
            "minecraft",
            "optifine/cit/a/test.properties",
            "items=stick",
            &files(&["minecraft:optifine/cit/a/test.png"]),
        )
        .unwrap();
        assert_eq!(
            r.out.texture.as_deref(),
            Some("eternal:cit/minecraft/optifine/cit/a/test")
        );
    }

    #[test]
    fn armor_rules_split_their_layers() {
        let r = parse_rule(
            "minecraft",
            "optifine/cit/armor/x.properties",
            "type=armor\nitems=diamond_chestplate\ntexture.diamond_layer_1=l1\ntexture.diamond_layer_2=l2",
            &files(&["minecraft:optifine/cit/armor/l1.png", "minecraft:optifine/cit/armor/l2.png"]),
        )
        .unwrap();
        let rules = CitRules::from_rules(vec![r]);
        let specs = rules.armor_assets(|_| Some("minecraft:diamond".into()));
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].humanoid.len(), 1);
        assert_eq!(specs[0].leggings.len(), 1);
        assert_eq!(specs[0].base.as_deref(), Some("minecraft:diamond"));
        let chest = ItemStackData::new(ItemKind::DiamondChestplate, 1);
        assert_eq!(rules.armor_asset(&chest).as_deref(), Some("eternal:cit/0"));
        assert!(
            rules
                .item_definition(&chest, &ItemContext::default())
                .is_none()
        );
    }

    #[test]
    fn wrapper_overrides_layer_zero_and_named_slots() {
        let out = Outputs {
            texture: Some("eternal:cit/a".into()),
            layers: vec![("layer1".into(), "eternal:cit/b".into())],
            ..Default::default()
        };
        let json: Value =
            serde_json::from_str(&wrapper("minecraft:item/diamond_sword", &out)).unwrap();
        assert_eq!(json["parent"], "minecraft:item/diamond_sword");
        assert_eq!(json["textures"]["layer0"], "eternal:cit/a");
        assert_eq!(json["textures"]["layer1"], "eternal:cit/b");
    }

    #[test]
    fn a_named_armor_rule_matches_its_worn_piece() {
        let r = parse_rule(
            "minecraft",
            "optifine/cit/armor/chest.properties",
            "type=armor\nitems=diamond_chestplate\ntexture.diamond_layer_1=chest_l1\nnbt.display.Name=Cit Plate\n",
            &files(&["minecraft:optifine/cit/armor/chest_l1.png"]),
        )
        .unwrap();
        let rules = CitRules::from_rules(vec![r]);
        let worn = named(ItemKind::DiamondChestplate, "Cit Plate");
        assert_eq!(rules.armor_asset(&worn).as_deref(), Some("eternal:cit/0"));
    }
}
