// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: a resource reload in two halves, as `Renderer::begin` already does
//! at startup. [`inputs`] reads the new view on the main thread (the resource
//! manager is thread-local); [`ResourceInputs::build`] bakes the block models
//! and stitches the atlas from those inputs alone, so it can run on a worker
//! while the game keeps drawing. The GPU upload and swap stay on the main
//! thread (`Renderer::reload_assets`).

use eternal_game::world::block::model::ModelInputs;
use eternal_game::world::block::render_assets::BlockRenderAssets;
use eternal_resources::ResourceManager;
use eternal_shaderpack::ShaderPack;

use super::pipelines::menu_overlay::PreparedFontAtlas;
use super::pipelines::shaderpack::PackPrograms;
use super::{PreparedResources, chunk};

/// What a reload reads from the resource view; owns everything, so it can move
/// to another thread.
pub struct ResourceInputs {
    menu_fonts: PreparedFontAtlas,
    model_inputs: ModelInputs,
    atlas_inputs: chunk::atlas::AtlasInputs,
}

pub fn inputs(resources: &dyn ResourceManager) -> std::io::Result<ResourceInputs> {
    // Eternal: the half that holds the frame up, logged to see how long.
    let started = std::time::Instant::now();
    let menu_fonts = PreparedFontAtlas::prepare(resources).map_err(std::io::Error::other)?;
    let model_inputs = ModelInputs::prepare(resources)
        .map_err(|error| std::io::Error::other(format!("prepare model resources: {error}")))?;
    let atlas_inputs = chunk::atlas::AtlasInputs::prepare(resources)
        .map_err(|error| std::io::Error::other(format!("prepare texture resources: {error}")))?;
    tracing::info!(
        "Resource reload read in {:.0} ms on the frame thread",
        started.elapsed().as_secs_f32() * 1000.0
    );
    Ok(ResourceInputs {
        menu_fonts,
        model_inputs,
        atlas_inputs,
    })
}

impl ResourceInputs {
    /// Bakes the models and stitches the atlas. Pure CPU work.
    pub fn build(self) -> PreparedResources {
        let Self {
            menu_fonts,
            model_inputs,
            atlas_inputs,
        } = self;
        let render_assets = BlockRenderAssets::load(&model_inputs, None, false, None);
        let (texture_names, generated_item_textures) =
            chunk::atlas::atlas_texture_names(&render_assets);
        let atlas = super::TextureAtlas::build_cpu(
            &atlas_inputs,
            &texture_names,
            &generated_item_textures,
            None,
        );
        PreparedResources {
            menu_fonts,
            render_assets,
            model_inputs,
            atlas,
        }
    }
}

/// A shader pack's programs for one dimension, compiling on a worker. The
/// render thread draws without the pack until it is finished, then makes the
/// pipelines from it.
pub struct PackCompile {
    pub dimension: String,
    handle: std::thread::JoinHandle<Result<PackPrograms, String>>,
}

impl PackCompile {
    pub fn spawn(pack: std::sync::Arc<ShaderPack>, dimension: &str) -> Self {
        let name = dimension.to_owned();
        let handle = std::thread::Builder::new()
            .name("shader-pack-compile".to_owned())
            .spawn(move || PackPrograms::compile(&pack, &name))
            .expect("spawn shader pack compile thread");
        Self {
            dimension: dimension.to_owned(),
            handle,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn join(self) -> Result<PackPrograms, String> {
        self.handle
            .join()
            .unwrap_or_else(|_| Err("the shader compile thread panicked".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    /// What moves to a worker and back must stay `Send`.
    #[test]
    fn worker_data_is_send() {
        assert_send::<ResourceInputs>();
        assert_send::<PreparedResources>();
        assert_send::<PackPrograms>();
        assert_send::<std::sync::Arc<ShaderPack>>();
    }
}
