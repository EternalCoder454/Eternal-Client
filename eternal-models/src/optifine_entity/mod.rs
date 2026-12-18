//! Eternal: the resource-pack entity features of the Entity Texture
//! Features and Entity Model Features mods, in OptiFine's documented
//! formats: random entity textures (`random`), emissive textures
//! (`<texture>_e.png`) and custom entity models (`cem`). Our own code; the
//! mods' licences cover theirs, not these formats.
//!
//! Everything is found and parsed as resources load; an entity's random
//! texture is chosen as it spawns, is renamed or changes what the rules ask,
//! never per frame. Without a pack that uses them nothing here runs.

pub mod anim;
pub mod cem;
pub mod properties;
pub mod random;
// Eternal: radians, continuous `rot_y`.
pub mod rot;
// Eternal: OptiFine's part names that depend on the mob.
pub mod part_names;
// Eternal: a pseudo `root` part that parents the whole model.
pub mod root;
// Eternal: variables settled before a model's first frame.
pub mod settle;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use eternal_resources::ResourceId;
use eternal_resources::managers::ResourceManager;
use pomme_registry::builtin::EntityKind;
use properties::Properties;
pub use random::{EntityProps, RandomTexture};

static CUSTOM_MODELS: AtomicBool = AtomicBool::new(true);
static RANDOM_TEXTURES: AtomicBool = AtomicBool::new(true);
/// Bumped whenever the loaded rules change, so entities choose again.
static GENERATION: AtomicU32 = AtomicU32::new(1);

/// Settings > Quality's "Custom Entity Models" and "Random/Emissive Entity
/// Textures".
pub fn set_enabled(custom_models: bool, random_textures: bool) {
    CUSTOM_MODELS.store(custom_models, Ordering::Relaxed);
    RANDOM_TEXTURES.store(random_textures, Ordering::Relaxed);
}

pub fn custom_models_enabled() -> bool {
    CUSTOM_MODELS.load(Ordering::Relaxed)
}

pub fn random_textures_enabled() -> bool {
    RANDOM_TEXTURES.load(Ordering::Relaxed)
}

pub fn bump_generation() -> u32 {
    GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

/// Eternal: whether `message` is new since the packs last loaded. A pack's
/// problem with a mob repeats for each of the mob's texture variants (48
/// times for the baby trader llama's missing chests, every session); it is
/// logged once, naming the first model it met.
pub(crate) fn first_warning(message: &str) -> bool {
    static SEEN: std::sync::Mutex<(u32, BTreeSet<String>)> =
        std::sync::Mutex::new((0, BTreeSet::new()));
    let generation = GENERATION.load(Ordering::Relaxed);
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.0 != generation {
        seen.0 = generation;
        seen.1.clear();
    }
    seen.1.insert(message.to_owned())
}

/// The random-texture rules of each entity kind, in the order of the
/// renderer's per-kind slots; what the game needs to choose an entity's
/// textures.
#[derive(Default)]
pub struct KindRules {
    pub generation: u32,
    pub kinds: HashMap<EntityKind, Vec<Arc<RandomTexture>>>,
}

impl KindRules {
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }
}

/// What an entity's textures were chosen from, compared each frame so a
/// change chooses again.
#[derive(Clone, PartialEq, Debug)]
struct ChoiceKey {
    generation: u32,
    name: Option<String>,
    baby: bool,
    profession: Option<(String, u32)>,
    color: Option<u8>,
    size: Option<u32>,
}

/// An entity's random texture choices, one per slot of its kind (0 the base
/// texture), kept on the entity.
#[derive(Default, Debug)]
pub struct EntityChoices {
    key: Option<ChoiceKey>,
    pub choices: Option<Arc<[u8]>>,
}

/// The parts of [`EntityProps`] that can change after spawning.
pub struct LiveProps<'a> {
    pub name: Option<&'a str>,
    pub baby: bool,
    pub profession: Option<(&'a str, u32)>,
    pub color: Option<u8>,
    pub size: Option<u32>,
}

impl EntityChoices {
    /// The choices, made again when the rules or `live` changed since; `spawn`
    /// fills in the rest of [`EntityProps`] only then.
    pub fn refresh(
        &mut self,
        rules: &KindRules,
        kind: EntityKind,
        live: LiveProps<'_>,
        spawn: impl FnOnce() -> EntityProps,
    ) -> Option<Arc<[u8]>> {
        let slots = rules.kinds.get(&kind)?;
        let fresh = self.key.as_ref().is_some_and(|k| {
            k.generation == rules.generation
                && k.name.as_deref() == live.name
                && k.baby == live.baby
                && k.profession.as_ref().map(|(p, l)| (p.as_str(), *l)) == live.profession
                && k.color == live.color
                && k.size == live.size
        });
        if !fresh {
            let mut props = spawn();
            props.name = live.name.map(str::to_owned);
            props.baby = live.baby;
            props.profession = live.profession.map(|(p, l)| (p.to_owned(), l));
            props.color = live.color;
            props.size = live.size;
            let choices: Arc<[u8]> = slots
                .iter()
                .map(|t| (t.choose(&props) - 1).min(255) as u8)
                .collect();
            self.key = Some(ChoiceKey {
                generation: rules.generation,
                name: props.name,
                baby: props.baby,
                profession: props.profession,
                color: props.color,
                size: props.size,
            });
            self.choices = Some(choices);
        }
        self.choices.clone()
    }
}

/// The pack's entity feature files, listed once per resource load.
pub struct PackFiles {
    random: BTreeSet<ResourceId>,
    cem: BTreeSet<ResourceId>,
    emissive_suffix: Option<String>,
    emissive: BTreeSet<ResourceId>,
}

impl PackFiles {
    pub fn list(resources: &dyn ResourceManager) -> Self {
        let list = |dir: &str, keep: &dyn Fn(&ResourceId) -> bool| -> BTreeSet<ResourceId> {
            resources
                .list_resources(dir, keep)
                .map(|m| m.into_keys().collect())
                .unwrap_or_default()
        };
        let random: BTreeSet<ResourceId> = list("optifine/random/entity", &|_| true)
            .into_iter()
            .chain(list("optifine/mob", &|_| true))
            .collect();
        // EMF also reads `emf/cem`, where Fresh Animations' player lives.
        let cem: BTreeSet<ResourceId> = list("optifine/cem", &|id| {
            id.path().ends_with(".jem") || id.path().ends_with(".jpm")
        })
        .into_iter()
        .chain(list("emf/cem", &|id| {
            id.path().ends_with(".jem") || id.path().ends_with(".jpm")
        }))
        .collect();
        // ETF's default suffix, unless the pack names its own.
        let emissive_suffix = read_text(
            resources,
            &eternal_resources::resource_id!("minecraft:optifine/emissive.properties"),
        )
        .map(|t| {
            Properties::parse(&t)
                .get("suffix.emissive")
                .unwrap_or("_e")
                .to_owned()
        })
        .or_else(|| Some("_e".to_owned()))
        .filter(|s| !s.is_empty());
        let emissive = match &emissive_suffix {
            Some(suffix) => {
                let tail = format!("{suffix}.png");
                list("textures/entity", &|id| id.path().ends_with(&tail))
                    .into_iter()
                    .chain(
                        random
                            .iter()
                            .filter(|id| id.path().ends_with(&tail))
                            .cloned(),
                    )
                    .collect()
            }
            None => BTreeSet::new(),
        };
        Self {
            random,
            cem,
            emissive_suffix,
            emissive,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.random.is_empty() && self.cem.is_empty() && self.emissive.is_empty()
    }

    /// The random alternatives of `texture` (`textures/entity/...png`):
    /// their ids, the base's first, and the rules choosing one.
    pub fn random_for(
        &self,
        resources: &dyn ResourceManager,
        texture: &ResourceId,
    ) -> Option<(Vec<ResourceId>, RandomTexture)> {
        if self.random.is_empty() {
            return None;
        }
        let rest = texture.path().strip_prefix("textures/entity/")?;
        let stem = rest.strip_suffix(".png")?;
        for dir in ["optifine/random/entity/", "optifine/mob/"] {
            let at = |path: String| ResourceId::from_parts(texture.namespace(), &path).ok();
            let props = at(format!("{dir}{stem}.properties"))
                .filter(|id| self.random.contains(id))
                .and_then(|id| read_text(resources, &id))
                .map(|t| RandomTexture::parse(&Properties::parse(&t)));
            let numbered =
                |i: u32| at(format!("{dir}{stem}{i}.png")).filter(|id| self.random.contains(id));
            let mut ids = vec![texture.clone()];
            let rules = match props {
                Some(rules) => {
                    // Every texture up to the highest a rule names; a gap
                    // draws the base.
                    for i in 2..=rules.max_index().min(256) {
                        ids.push(numbered(i).unwrap_or_else(|| texture.clone()));
                    }
                    rules
                }
                None => {
                    let mut i = 2;
                    while let Some(id) = numbered(i) {
                        ids.push(id);
                        i += 1;
                    }
                    RandomTexture::default()
                }
            };
            if ids.len() > 1 {
                return Some((
                    ids.clone(),
                    RandomTexture {
                        count: ids.len() as u32,
                        ..rules
                    },
                ));
            }
        }
        None
    }

    /// `texture`'s emissive layer, `<texture><suffix>.png`.
    pub fn emissive_for(&self, texture: &ResourceId) -> Option<ResourceId> {
        let suffix = self.emissive_suffix.as_deref()?;
        let stem = texture.path().strip_suffix(".png")?;
        let id =
            ResourceId::from_parts(texture.namespace(), &format!("{stem}{suffix}.png")).ok()?;
        self.emissive.contains(&id).then_some(id)
    }

    /// The custom model for `name` (an entity id such as `pig`, or
    /// `pig_baby`), and where its texture is.
    pub fn jem_for(
        &self,
        resources: &dyn ResourceManager,
        name: &str,
    ) -> Option<(cem::JemModel, Option<ResourceId>)> {
        if self.cem.is_empty() {
            return None;
        }
        let candidates = [
            format!("optifine/cem/{name}.jem"),
            format!("optifine/cem/{name}/{name}.jem"),
            format!("emf/cem/{name}.jem"),
        ];
        let id = candidates
            .iter()
            .filter_map(|p| ResourceId::from_parts("minecraft", p).ok())
            .find(|id| self.cem.contains(id))?;
        let text = read_text(resources, &id)?;
        let dir = id.path().rsplit_once('/').map_or("", |(d, _)| d).to_owned();
        let load = |file: &str| {
            let path = resolve_path(&dir, file, "jpm")?;
            read_text(resources, &ResourceId::from_parts(path.0, &path.1).ok()?)
        };
        let jem = match cem::parse_jem(&text, &load) {
            Ok(jem) => jem,
            Err(e) => {
                tracing::warn!("CEM: {id:?}: {e}");
                return None;
            }
        };
        let texture = jem
            .texture
            .as_deref()
            .and_then(|t| resolve_path(&dir, t, "png"))
            .and_then(|(ns, p)| ResourceId::from_parts(ns, &p).ok());
        Some((jem, texture))
    }
}

/// OptiFine's path rules for a file a `.jem` names: a bare name is in the
/// jem's folder, `./x` too, `~/x` is under `optifine/`, `ns:x` and `x/y`
/// are from the namespace's root. Adds `.ext` when missing.
fn resolve_path<'a>(dir: &str, file: &'a str, ext: &str) -> Option<(&'a str, String)> {
    let (ns, file) = match file.split_once(':') {
        Some((ns, f)) => (ns, f),
        None => ("minecraft", file),
    };
    let mut path = if let Some(rest) = file.strip_prefix("./") {
        format!("{dir}/{rest}")
    } else if let Some(rest) = file.strip_prefix("~/") {
        format!("optifine/{rest}")
    } else if file.contains('/') {
        file.to_owned()
    } else {
        format!("{dir}/{file}")
    };
    if !path.ends_with(&format!(".{ext}")) {
        path.push('.');
        path.push_str(ext);
    }
    Some((ns, path))
}

fn read_text(resources: &dyn ResourceManager, id: &ResourceId) -> Option<String> {
    let bytes = eternal_resources::assets::resource_content(resources, id)
        .ok()?
        .read_all()
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// The `optifine/cem` names of an entity kind: its id, as OptiFine names
/// most models.
pub fn cem_name(kind: EntityKind) -> &'static str {
    let id = kind.to_str();
    id.strip_prefix("minecraft:").unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jem_paths_resolve_like_optifine() {
        let dir = "optifine/cem";
        assert_eq!(
            resolve_path(dir, "leg.jpm", "jpm"),
            Some(("minecraft", "optifine/cem/leg.jpm".into()))
        );
        assert_eq!(
            resolve_path(dir, "./parts/leg", "jpm"),
            Some(("minecraft", "optifine/cem/parts/leg.jpm".into()))
        );
        assert_eq!(
            resolve_path(dir, "~/tex/pig", "png"),
            Some(("minecraft", "optifine/tex/pig.png".into()))
        );
        assert_eq!(
            resolve_path(dir, "textures/entity/pig/x.png", "png"),
            Some(("minecraft", "textures/entity/pig/x.png".into()))
        );
        assert_eq!(
            resolve_path(dir, "mod:textures/a", "png"),
            Some(("mod", "textures/a.png".into()))
        );
    }

    #[test]
    fn choices_are_made_again_only_when_something_they_read_changes() {
        let rules = KindRules {
            generation: 7,
            kinds: HashMap::from([(
                EntityKind::Pig,
                vec![Arc::new(RandomTexture {
                    count: 3,
                    ..RandomTexture::parse(&Properties::parse(
                        "textures.1=3\nname.1=Bob\ntextures.2=2\n",
                    ))
                })],
            )]),
        };
        let mut c = EntityChoices::default();
        let live = |name| LiveProps {
            name,
            baby: false,
            profession: None,
            color: None,
            size: None,
        };
        let spawns = std::cell::Cell::new(0);
        let spawn = || {
            spawns.set(spawns.get() + 1);
            EntityProps::default()
        };
        assert_eq!(
            c.refresh(&rules, EntityKind::Pig, live(None), spawn)
                .as_deref(),
            Some(&[1u8][..])
        );
        assert_eq!(
            c.refresh(&rules, EntityKind::Pig, live(None), spawn)
                .as_deref(),
            Some(&[1u8][..])
        );
        assert_eq!(
            c.refresh(&rules, EntityKind::Pig, live(Some("Bob")), spawn)
                .as_deref(),
            Some(&[2u8][..])
        );
        assert_eq!(spawns.get(), 2);
        assert!(
            c.refresh(&rules, EntityKind::Cow, live(None), spawn)
                .is_none()
        );
    }
}
