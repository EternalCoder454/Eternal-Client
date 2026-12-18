//! Eternal: OptiFine custom animations
//! (`assets/*/optifine/anim/**/*.properties`, the format Animatica reads),
//! built in. A file copies tiles of its `from` image into a rectangle of its
//! `to` texture, a frame at a time.
//!
//! - Block-atlas textures: the targets are planned when the atlas is built
//!   ([`plan_atlas`]) and live in the [`TextureAtlas`]; each frame's copy goes
//!   into the sprite's atlas rectangle, as vanilla's animated sprites do
//!   ([`record_atlas`]).
//! - Entity textures and other standalone ones: the loader calls [`attach`]
//!   with the texture it made, and [`record_standalone`] updates it.
//!
//! Animations run on the texture clock (`tick`, once per client tick that runs
//! any, like vanilla's) and stop when resources reload: the atlas is rebuilt
//! and [`clear`] drops the standalone ones.
//!
//! Video Settings' Custom Animations turns it off; the option reloads
//! resources so the textures go back to their first frame.
//!
//! [`TextureAtlas`]: crate::chunk::atlas::TextureAtlas

pub mod properties;
pub mod timing;

mod target;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use eternal_resources::{ResourceContent, ResourceId, ResourceManager};
use eternal_rhi as rhi;
use properties::AnimProps;
pub use target::Target;

static ENABLED: AtomicBool = AtomicBool::new(true);
static TICK: AtomicU64 = AtomicU64::new(0);
static DEFS: Mutex<Option<Arc<Defs>>> = Mutex::new(None);

thread_local! {
    /// Standalone textures being animated (render thread only).
    static STANDALONE: RefCell<Vec<(rhi::backend::TextureHandle, Target)>> =
        const { RefCell::new(Vec::new()) };
}

/// Sets Video Settings' Custom Animations; true when it changed.
pub fn set_enabled(enabled: bool) -> bool {
    ENABLED.swap(enabled, Ordering::Relaxed) != enabled
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// A file and the image it plays, decoded.
pub struct Decoded {
    pub props: AnimProps,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Every animation a reload found, by target texture.
#[derive(Default)]
pub struct Defs {
    by_target: HashMap<ResourceId, Vec<Arc<Decoded>>>,
}

/// What a reload reads from the resource view: the property files and the
/// images they play.
#[derive(Default)]
pub struct Inputs {
    files: Vec<(AnimProps, ResourceContent)>,
}

impl Inputs {
    pub fn prepare(resources: &dyn ResourceManager) -> Self {
        let mut inputs = Self::default();
        if !enabled() {
            return inputs;
        }
        for root in ["optifine", "mcpatcher"] {
            let Ok(listed) = resources.list_resources(root, &|id| {
                id.path().ends_with(".properties") && id.path().contains("/anim/")
            }) else {
                continue;
            };
            for (id, resource) in listed {
                let Ok(bytes) = resource.content().read_bytes(1 << 20) else {
                    continue;
                };
                let Some(props) =
                    properties::parse(id.namespace(), id.path(), &String::from_utf8_lossy(&bytes))
                else {
                    tracing::warn!("Custom animation {id}: needs from and to");
                    continue;
                };
                let Some(from) = ResourceId::from_parts(&props.from.namespace, &props.from.path)
                    .ok()
                    .and_then(|from| resources.get_resource(&from).ok().flatten())
                else {
                    tracing::warn!("Custom animation {id}: no image {}", props.from.path);
                    continue;
                };
                inputs.files.push((props, from.content().clone()));
            }
        }
        inputs
    }

    /// Decodes the images; pure CPU work.
    pub fn build(&self) -> Defs {
        let mut defs = Defs::default();
        for (props, content) in &self.files {
            let Some((rgba, width, height)) = eternal_resources::png::load_resource_png(content)
            else {
                tracing::warn!("Custom animation image {} won't load", props.from.path);
                continue;
            };
            let Ok(to) = ResourceId::from_parts(&props.to.namespace, &props.to.path) else {
                continue;
            };
            defs.by_target
                .entry(to)
                .or_default()
                .push(Arc::new(Decoded {
                    props: props.clone(),
                    rgba,
                    width,
                    height,
                }));
        }
        defs
    }
}

/// The atlas names a texture file may go by, most specific first.
fn atlas_names(to: &ResourceId) -> Vec<String> {
    let Some(rest) = to
        .path()
        .strip_prefix("textures/")
        .and_then(|p| p.strip_suffix(".png"))
    else {
        return Vec::new();
    };
    if to.namespace() != "minecraft" {
        return vec![format!("{}:{rest}", to.namespace())];
    }
    let mut names = vec![rest.to_string()];
    if let Some(block) = rest.strip_prefix("block/") {
        names.push(block.to_string());
    }
    names
}

/// A sprite's level-0 origin and size in the atlas.
pub type Placed = ([u32; 2], [u32; 2]);

/// Targets for the sprites of an atlas under construction: `place` gives a
/// sprite name's level-0 origin and size in the atlas.
pub fn plan_atlas(
    inputs: &Inputs,
    place: &dyn Fn(&str) -> Option<Placed>,
    mip_levels: u32,
) -> (Arc<Defs>, Vec<Target>) {
    let defs = Arc::new(inputs.build());
    let mut targets = Vec::new();
    for (to, list) in &defs.by_target {
        let Some((origin, size)) = atlas_names(to).iter().find_map(|name| place(name)) else {
            continue;
        };
        for decoded in list {
            match Target::new(decoded, origin, size, mip_levels) {
                Some(target) => targets.push(target),
                None => tracing::warn!("Custom animation for {to} can't play"),
            }
        }
    }
    (defs, targets)
}

/// The atlas is up: its animations play from the first tick, and entity
/// textures made from here on pick theirs up.
pub fn install(defs: Arc<Defs>) {
    TICK.store(0, Ordering::Relaxed);
    *DEFS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(defs);
}

/// A client tick that runs the texture animations.
pub fn tick() {
    TICK.fetch_add(1, Ordering::Relaxed);
}

/// Copies this tick's frame of each atlas animation in.
pub fn record_atlas(
    targets: &mut [Target],
    encoder: &rhi::backend::CommandEncoder,
    frame: usize,
    atlas: rhi::backend::TextureHandle,
    mips: u32,
) {
    let tick = TICK.load(Ordering::Relaxed);
    for target in targets {
        target.record(encoder, frame, tick, atlas, mips);
    }
}

/// A standalone texture was made for the file `key`: animates it if a pack
/// says to.
pub fn attach(
    device: &rhi::backend::Device,
    key: &ResourceId,
    texture: &rhi::backend::Texture,
    width: u32,
    height: u32,
) {
    let Some(defs) = DEFS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    else {
        return;
    };
    let Some(list) = defs.by_target.get(key) else {
        return;
    };
    for decoded in list {
        let Some(mut target) = Target::new(decoded, [0, 0], [width, height], 1) else {
            tracing::warn!("Custom animation for {key} can't play");
            continue;
        };
        target.init_gpu(device);
        STANDALONE.with(|list| list.borrow_mut().push((texture.handle(), target)));
    }
}

pub fn record_standalone(encoder: &rhi::backend::CommandEncoder, frame: usize) {
    let tick = TICK.load(Ordering::Relaxed);
    STANDALONE.with(|list| {
        for (texture, target) in list.borrow_mut().iter_mut() {
            target.record(encoder, frame, tick, *texture, 1);
        }
    });
}

/// Resources reload: the standalone textures are about to be replaced.
pub fn clear(device: &rhi::backend::Device) {
    STANDALONE.with(|list| {
        for (_, mut target) in list.borrow_mut().drain(..) {
            target.destroy(device);
        }
    });
    *DEFS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}
