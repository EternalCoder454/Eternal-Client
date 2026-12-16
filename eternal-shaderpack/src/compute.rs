//! Eternal: a pack's compute programs (`shadowcomp.csh`, `deferred_a.csh`,
//! ...), Iris's `*.csh`: translated like the other programs and compiled for
//! Vulkan, with the dispatch size the program asks for.

use std::sync::LazyLock;

use regex::Regex;

use crate::glsl::compile::{self, ShaderStage};
use crate::glsl::translate::{self, Translated};
use crate::images::ImageDecl;

/// How many workgroups a compute program runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkGroups {
    /// `const ivec3 workGroups`: this many, whatever the screen.
    Fixed([u32; 3]),
    /// `const vec2 workGroupsRender`: enough to cover this fraction of the
    /// screen, one invocation a pixel. Iris's default is the whole screen.
    Render([f32; 2]),
}

impl WorkGroups {
    /// The workgroup counts for a `width` × `height` screen.
    pub fn count(self, local_size: [u32; 3], width: u32, height: u32) -> [u32; 3] {
        match self {
            Self::Fixed(groups) => groups,
            Self::Render([x, y]) => {
                let cover = |pixels: u32, fraction: f32, local: u32| {
                    ((pixels as f32 * fraction).ceil() as u32).div_ceil(local.max(1))
                };
                [
                    cover(width, x, local_size[0]),
                    cover(height, y, local_size[1]),
                    1,
                ]
            }
        }
    }
}

/// A compiled compute program.
pub struct CompiledCompute {
    pub path: String,
    pub spirv: Vec<u32>,
    pub interface: Translated,
    pub local_size: [u32; 3],
    pub work_groups: WorkGroups,
    /// Iris's `indirect.<program> = <buffer> <offset>`: the workgroup counts
    /// are read from that `bufferObject` at that byte offset instead.
    pub indirect: Option<(u32, u64)>,
}

/// Translates and compiles the compute program `text` (preprocessed, with
/// Iris's macros) at `path`.
pub fn compile(path: &str, text: &str, images: &[ImageDecl]) -> Result<CompiledCompute, String> {
    let interface = translate::translate_compute(text, images).map_err(|e| e.to_string())?;
    let source = &interface.vertex;
    let spirv = compile::compile(ShaderStage::Compute, source).map_err(|e| e.to_string())?;
    Ok(CompiledCompute {
        path: path.to_owned(),
        spirv,
        local_size: local_size(source),
        work_groups: work_groups(source),
        interface,
        indirect: None,
    })
}

/// `layout(local_size_x = 8, ...) in;`, each size 1 when not given.
fn local_size(source: &str) -> [u32; 3] {
    static LAYOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"layout\s*\(([^)]*local_size[^)]*)\)\s*in\s*;").expect("static regex")
    });
    static SIZE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"local_size_([xyz])\s*=\s*(\d+)").expect("static regex"));
    let mut size = [1; 3];
    if let Some(layout) = LAYOUT.captures(source) {
        for c in SIZE.captures_iter(&layout[1]) {
            let axis = match &c[1] {
                "x" => 0,
                "y" => 1,
                _ => 2,
            };
            size[axis] = c[2].parse().unwrap_or(1);
        }
    }
    size
}

/// The program's `workGroups` or `workGroupsRender` constant.
fn work_groups(source: &str) -> WorkGroups {
    static FIXED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"const\s+ivec3\s+workGroups\s*=\s*ivec3\s*\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)",
        )
        .expect("static regex")
    });
    static RENDER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"const\s+vec2\s+workGroupsRender\s*=\s*vec2\s*\(\s*([0-9.]+)\s*(?:,\s*([0-9.]+)\s*)?\)",
        )
        .expect("static regex")
    });
    if let Some(c) = FIXED.captures(source) {
        let n = |i: usize| c[i].parse().unwrap_or(1);
        return WorkGroups::Fixed([n(1), n(2), n(3)]);
    }
    if let Some(c) = RENDER.captures(source) {
        let x: f32 = c[1].parse().unwrap_or(1.0);
        let y = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(x);
        return WorkGroups::Render([x, y]);
    }
    WorkGroups::Render([1.0, 1.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_dispatch_size() {
        let source = "layout (local_size_x = 8, local_size_y = 4) in;\n\
                      const ivec3 workGroups = ivec3(16, 8, 16);\n";
        assert_eq!(local_size(source), [8, 4, 1]);
        assert_eq!(work_groups(source), WorkGroups::Fixed([16, 8, 16]));
        let render = "const vec2 workGroupsRender = vec2(0.5, 0.5);";
        assert_eq!(work_groups(render), WorkGroups::Render([0.5, 0.5]));
        assert_eq!(
            WorkGroups::Render([0.5, 0.5]).count([8, 8, 1], 1920, 1080),
            [120, 68, 1]
        );
        assert_eq!(work_groups(""), WorkGroups::Render([1.0, 1.0]));
    }

    #[test]
    fn compiles_a_flood_fill_step() {
        let images = crate::images::parse(&[
            (
                "image.voxel_img".to_owned(),
                "voxelSampler red_integer r8ui unsigned_int true false 16 16 16".to_owned(),
            ),
            (
                "image.light_img".to_owned(),
                "lightSampler rgba rgba16f half_float false false 16 16 16".to_owned(),
            ),
        ]);
        assert_eq!(images.len(), 2, "{images:?}");
        let text = "#version 430 compatibility\n\
                    layout (local_size_x = 8, local_size_y = 8, local_size_z = 8) in;\n\
                    const ivec3 workGroups = ivec3(2, 2, 2);\n\
                    uniform int frameCounter;\n\
                    uniform usampler3D voxelSampler;\n\
                    writeonly uniform image3D light_img;\n\
                    void main() {\n\
                        ivec3 pos = ivec3(gl_GlobalInvocationID);\n\
                        uint voxel = texelFetch(voxelSampler, pos, 0).r;\n\
                        imageStore(light_img, pos, vec4(float(voxel), float(frameCounter), 0.0, 1.0));\n\
                    }\n";
        let compiled = compile("shadowcomp", text, &images).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(compiled.local_size, [8, 8, 8]);
        assert_eq!(compiled.work_groups, WorkGroups::Fixed([2, 2, 2]));
        assert!(compiled.interface.uses_images);
        assert!(!compiled.spirv.is_empty());
    }
}
