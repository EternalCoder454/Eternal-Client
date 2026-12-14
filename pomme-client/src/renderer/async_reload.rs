// SPDX-License-Identifier: GPL-3.0-or-later
//! Eternal: a resource reload in two halves, as `Renderer::begin` already does
//! at startup. [`inputs`] reads the new view on the main thread (the resource
//! manager is thread-local); [`ResourceInputs::build`] bakes the block models
//! and stitches the atlas from those inputs alone, so it can run on a worker
//! while the game keeps drawing. The GPU upload and swap stay on the main
//! thread (`Renderer::reload_assets`).

use super::pipelines::menu_overlay::PreparedFontAtlas;
use super::pipelines::shaderpack::PackPrograms;
use super::{PreparedResources, chunk};
use crate::resources::ResourceManager;
use crate::shaderpack::ShaderPack;
use crate::world::block::model::ModelInputs;
use crate::world::block::render_assets::BlockRenderAssets;

/// What a reload reads from the resource view; owns everything, so it can move
/// to another thread.
pub(crate) struct ResourceInputs {
    menu_fonts: PreparedFontAtlas,
    model_inputs: ModelInputs,
    atlas_inputs: chunk::atlas::AtlasInputs,
}

pub(super) fn inputs(resources: &dyn ResourceManager) -> std::io::Result<ResourceInputs> {
    let menu_fonts = PreparedFontAtlas::prepare(resources).map_err(std::io::Error::other)?;
    let model_inputs = ModelInputs::prepare(resources)
        .map_err(|error| std::io::Error::other(format!("prepare model resources: {error}")))?;
    let atlas_inputs = chunk::atlas::AtlasInputs::prepare(resources)
        .map_err(|error| std::io::Error::other(format!("prepare texture resources: {error}")))?;
    Ok(ResourceInputs {
        menu_fonts,
        model_inputs,
        atlas_inputs,
    })
}

impl ResourceInputs {
    /// Bakes the models and stitches the atlas. Pure CPU work.
    pub(crate) fn build(self) -> PreparedResources {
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
pub(crate) struct PackCompile {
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
