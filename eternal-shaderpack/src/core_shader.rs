//! Eternal: resource packs' core shader overrides
//! (`assets/minecraft/shaders/core/<name>.vsh` and `.fsh`), compiled for
//! Vulkan. A server pack such as MineTanki's replaces vanilla's `text`,
//! `gui`, `position_tex_color`, `item` and `rendertype_lines` programs and
//! reads vanilla's exact inputs: its uniform blocks, vertex attributes and
//! `gl_VertexID`.
//!
//! The pack's program runs behind an adapter, as `glsl::translate` does for
//! shader packs: its vertex inputs become globals the renderer's own
//! `main` fills from its own vertex data before calling the pack's, and
//! vanilla's uniform blocks are pinned to fixed bindings the renderer fills
//! with vanilla's values.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::alpha_test::AlphaTest;
use crate::glsl::compile::{self, ShaderStage};
use crate::glsl::translate::{self, Prelude, ProgramSource, Sampler};

/// The descriptor set vanilla's uniform blocks are bound in. Set 0 is the
/// translator's loose-uniform block (core shaders have none) and set 1 its
/// samplers.
pub const BLOCK_SET: u32 = 2;

/// Vanilla's uniform blocks and their bindings in [`BLOCK_SET`].
pub const BLOCKS: [(&str, u32); 5] = [
    ("Globals", 0),
    ("Projection", 1),
    ("DynamicTransforms", 2),
    ("Fog", 3),
    ("Lighting", 4),
];

/// A block the pack declares that vanilla doesn't fill: bound to a zeroed
/// buffer at this binding and up.
pub const EXTRA_BLOCK_BASE: u32 = 8;

/// The deepest import chain followed, against an import cycle.
const MAX_DEPTH: usize = 32;

/// The renderer's side of a core program: its own vertex inputs and the
/// GLSL that fills the pack's attributes from them.
#[derive(Clone, Copy)]
pub struct Adapter<'a> {
    /// Declarations before the pack's code: the renderer's `layout(location)`
    /// inputs and any helpers.
    pub decls: &'a str,
    /// The pack attributes (`Position`, `Color`, `UV0`, ...) as GLSL
    /// expressions over the renderer's inputs; the rest read zero.
    pub attributes: &'a [(&'a str, &'a str)],
    /// What the pack's `gl_VertexIndex` (less `gl_BaseVertex`) reads: an
    /// `int` with the vertex's corner, `index & 3`, in vanilla's quad order.
    pub vertex_index: &'a str,
}

/// [`Adapter::vertex_index`] for a draw of indexed quads from vertex 0.
pub const QUAD_VERTEX_INDEX: &str = "int(gl_VertexIndex)";

/// A compiled core program.
pub struct CoreProgram {
    pub vertex: Vec<u32>,
    pub fragment: Vec<u32>,
    /// The pack's samplers (`Sampler0`, `Sampler2`, ...): texture `2n` and
    /// sampler `2n + 1` of set 1, in this order.
    pub samplers: Vec<Sampler>,
    /// Blocks the pack declares that aren't vanilla's, with their bindings.
    pub extra_blocks: Vec<(String, u32)>,
    /// The vanilla blocks the program declares.
    pub blocks: BTreeSet<&'static str>,
}

#[derive(Debug, thiserror::Error)]
pub enum CoreShaderError {
    #[error("{0} not found")]
    Missing(String),
    #[error("import cycle or chain deeper than {MAX_DEPTH} at {0}")]
    TooDeep(String),
    #[error("{0}")]
    Translate(#[from] translate::TranslateError),
    #[error("{0}")]
    Compile(#[from] compile::CompileError),
}

/// Where an import's text is: vanilla's `<minecraft:fog.glsl>` is
/// `minecraft:shaders/include/fog.glsl`; a quoted name is beside the file
/// that imports it.
fn import_path(spec: &str, quoted: bool, importer: &str) -> String {
    if quoted {
        let dir = importer.rsplit_once('/').map_or("", |(dir, _)| dir);
        return format!("{dir}/{spec}");
    }
    let (namespace, path) = spec.split_once(':').unwrap_or(("minecraft", spec));
    format!("{namespace}:shaders/include/{path}")
}

/// `source` with its `#moj_import` and `#include` lines replaced by the
/// imported text, each file once (vanilla skips an import it has already
/// made). `read` resolves a `namespace:path` through the resource packs,
/// vanilla's last.
pub fn expand_imports(
    source: &str,
    path: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoreShaderError> {
    let mut seen = BTreeSet::new();
    let mut out = String::with_capacity(source.len());
    expand_into(source, path, read, &mut seen, &mut out, 0)?;
    Ok(out)
}

fn expand_into(
    source: &str,
    path: &str,
    read: &dyn Fn(&str) -> Option<String>,
    seen: &mut BTreeSet<String>,
    out: &mut String,
    depth: usize,
) -> Result<(), CoreShaderError> {
    static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s*#\s*(?:moj_import|include)\s*(?:<([^>]+)>|"([^"]+)")"#).expect("regex")
    });
    if depth > MAX_DEPTH {
        return Err(CoreShaderError::TooDeep(path.to_owned()));
    }
    for line in source.lines() {
        let Some(caps) = IMPORT.captures(line) else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let (spec, quoted) = match (caps.get(1), caps.get(2)) {
            (Some(spec), _) => (spec.as_str(), false),
            (_, Some(spec)) => (spec.as_str(), true),
            _ => unreachable!("one of the two groups matches"),
        };
        let target = import_path(spec, quoted, path);
        if !seen.insert(target.clone()) {
            continue;
        }
        let text = read(&target).ok_or_else(|| CoreShaderError::Missing(target.clone()))?;
        expand_into(&text, &target, read, seen, out, depth + 1)?;
    }
    Ok(())
}

/// `source` with `defines` added after its `#version` line, as vanilla
/// adds a pipeline's shader defines.
pub fn with_defines(source: &str, defines: &[(&str, &str)]) -> String {
    let block: String = defines
        .iter()
        .map(|(name, value)| format!("#define {name} {value}\n"))
        .collect();
    match source.find("#version") {
        Some(start) => {
            let end = source[start..]
                .find('\n')
                .map_or(source.len(), |i| start + i + 1);
            format!("{}{block}{}", &source[..end], &source[end..])
        }
        None => format!("{block}{source}"),
    }
}

/// Pins every `uniform <Block> {` to [`BLOCK_SET`]: vanilla's at their
/// [`BLOCKS`] binding, the rest from [`EXTRA_BLOCK_BASE`] in name order.
/// Returns the vanilla blocks seen and the others' bindings.
fn pin_blocks(
    source: &str,
    extras: &mut Vec<(String, u32)>,
    vanilla: &mut BTreeSet<&'static str>,
) -> String {
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)(?:layout\s*\(([^)]*)\)\s*)?uniform\s+([A-Za-z_]\w*)\s*\{").expect("regex")
    });
    BLOCK
        .replace_all(source, |caps: &regex::Captures| {
            let name = &caps[2];
            let binding = match BLOCKS.iter().find(|(n, _)| *n == name) {
                Some((n, b)) => {
                    vanilla.insert(n);
                    *b
                }
                None => match extras.iter().find(|(n, _)| n == name) {
                    Some((_, b)) => *b,
                    None => {
                        let b = EXTRA_BLOCK_BASE + extras.len() as u32;
                        extras.push((name.to_owned(), b));
                        b
                    }
                },
            };
            format!("layout(std140, set = {BLOCK_SET}, binding = {binding}) uniform {name} {{")
        })
        .into_owned()
}

/// Translates and compiles a core program: `vsh` and `fsh` already
/// expanded ([`expand_imports`]), with the pipeline's `defines`, fed by
/// `adapter`.
pub fn compile_core(
    vsh: &str,
    fsh: &str,
    defines: &[(&str, &str)],
    adapter: Adapter,
) -> Result<CoreProgram, CoreShaderError> {
    let mut extra_blocks = Vec::new();
    let mut blocks = BTreeSet::new();
    // The renderer starts each core draw at vertex 0 (`firstVertex` and
    // `vertexOffset` 0, the buffer bound at the draw's offset), so a pack's
    // draw-relative `gl_VertexID - gl_BaseVertex` is the adapter's vertex
    // index. naga types `gl_BaseVertex` unsigned, which wouldn't subtract.
    static BASE_VERTEX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bgl_BaseVertex(?:ARB)?\b").expect("regex"));
    // 26.x packs may name Vulkan's `gl_VertexIndex` themselves; GLSL's
    // `gl_VertexID` is a signed `int` and they use it as one.
    static VERTEX_INDEX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bgl_VertexIndex\b").expect("regex"));
    let vsh = BASE_VERTEX.replace_all(vsh, "0");
    let vsh = VERTEX_INDEX.replace_all(&vsh, adapter.vertex_index);
    let vertex = pin_blocks(&with_defines(&vsh, defines), &mut extra_blocks, &mut blocks);
    let fragment = pin_blocks(&with_defines(fsh, defines), &mut extra_blocks, &mut blocks);
    // Vulkan's clip space has Y down and Z from 0; the pack writes OpenGL's.
    let vertex_main = "\nvoid main() {\n    pomme_attributes();\n    pack_main();\n    \
                       gl_Position.y = -gl_Position.y;\n    \
                       gl_Position.z = (gl_Position.z + gl_Position.w) * 0.5;\n}\n";
    let translated = translate::translate(
        ProgramSource {
            vertex: &vertex,
            fragment: &fragment,
        },
        Prelude {
            decls: adapter.decls,
            main: vertex_main,
            attributes: adapter.attributes,
        },
        Prelude {
            decls: "",
            main: "\nvoid main() {\n    pack_main();\n}\n",
            attributes: &[],
        },
        false,
        AlphaTest::OFF,
        &[],
    )?;
    Ok(CoreProgram {
        vertex: compile::compile(ShaderStage::Vertex, &translated.vertex)?,
        fragment: compile::compile(ShaderStage::Fragment, &translated.fragment)?,
        samplers: translated.samplers,
        extra_blocks,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const GUI_ADAPTER: Adapter = Adapter {
        decls: "layout(location = 0) in vec2 e_pos;\nlayout(location = 1) in vec4 e_color;\n",
        attributes: &[("Position", "vec3(e_pos, 0.0)"), ("Color", "e_color")],
        vertex_index: QUAD_VERTEX_INDEX,
    };

    fn includes() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "minecraft:shaders/include/dynamictransforms.glsl".to_owned(),
                "#ifndef DT\n#define DT\nlayout(std140) uniform DynamicTransforms {\n    \
                 mat4 ModelViewMat;\n    mat4 TextureMat;\n    vec4 ColorModulator;\n    \
                 vec3 ModelOffset;\n};\n#endif\n"
                    .to_owned(),
            ),
            (
                "minecraft:shaders/include/projection.glsl".to_owned(),
                "layout(std140) uniform Projection {\n    mat4 ProjMat;\n};\n".to_owned(),
            ),
        ])
    }

    fn expand(source: &str) -> String {
        let files = includes();
        expand_imports(source, "minecraft:shaders/core/gui.vsh", &|p| {
            files.get(p).cloned()
        })
        .unwrap()
    }

    #[test]
    fn imports_expand_once_and_missing_ones_fail() {
        let text = expand(
            "#version 330\n#moj_import <minecraft:projection.glsl>\n\
             #include <minecraft:projection.glsl>\nvoid main() {}\n",
        );
        assert_eq!(text.matches("uniform Projection").count(), 1);
        let err = expand_imports("#moj_import <x:nope.glsl>\n", "p", &|_| None).unwrap_err();
        assert!(err.to_string().contains("x:shaders/include/nope.glsl"));
    }

    #[test]
    fn defines_go_after_the_version_line() {
        let text = with_defines("#version 330\nvoid main() {}\n", &[("IS_GRAYSCALE", "")]);
        assert!(text.starts_with("#version 330\n#define IS_GRAYSCALE \n"));
    }

    #[test]
    fn a_vanilla_gui_program_compiles_behind_an_adapter() {
        let vsh = expand(
            "#version 330\n#include <minecraft:dynamictransforms.glsl>\n\
             #include <minecraft:projection.glsl>\nin vec3 Position;\nin vec4 Color;\n\
             out vec4 vertexColor;\nvoid main() {\n    \
             gl_Position = ProjMat * ModelViewMat * vec4(Position, 1.0);\n    \
             vertexColor = Color;\n}\n",
        );
        let fsh = expand(
            "#version 330\n#include <minecraft:dynamictransforms.glsl>\n\
             in vec4 vertexColor;\nout vec4 fragColor;\nvoid main() {\n    \
             if (vertexColor.a == 0.0) discard;\n    \
             fragColor = vertexColor * ColorModulator;\n}\n",
        );
        let program = compile_core(&vsh, &fsh, &[], GUI_ADAPTER).unwrap();
        assert!(program.blocks.contains("Projection"));
        assert!(program.blocks.contains("DynamicTransforms"));
        assert!(program.extra_blocks.is_empty());
        assert!(!program.vertex.is_empty() && !program.fragment.is_empty());
    }

    #[test]
    fn samplers_and_vertex_ids_translate() {
        let vsh = "#version 330\nlayout(std140) uniform Projection { mat4 ProjMat; };\n\
                   in vec3 Position;\nin vec2 UV0;\nout vec2 texCoord0;\n\
                   void main() {\n    gl_Position = ProjMat * vec4(Position, 1.0);\n    \
                   texCoord0 = UV0 + float(gl_VertexID % 4);\n}\n";
        let fsh = "#version 330\nuniform sampler2D Sampler0;\nin vec2 texCoord0;\n\
                   out vec4 fragColor;\nvoid main() {\n    \
                   fragColor = texture(Sampler0, texCoord0) + \
                   texelFetch(Sampler0, ivec2(0), 0);\n}\n";
        let adapter = Adapter {
            decls: "layout(location = 0) in vec3 e_pos;\nlayout(location = 1) in vec2 e_uv;\n",
            attributes: &[("Position", "e_pos"), ("UV0", "e_uv")],
            vertex_index: QUAD_VERTEX_INDEX,
        };
        let program = compile_core(vsh, fsh, &[], adapter).unwrap();
        assert_eq!(program.samplers.len(), 1);
        assert_eq!(program.samplers[0].name, "Sampler0");
    }
}

/// MineTanki's server pack compiled as 26.4 resolves it (`v104`, then
/// `scope`, then the pack's root, then vanilla). Needs the pack's shaders
/// extracted to `$MINETANKI_SHADERS` and vanilla's to `$VANILLA_ASSETS`.
#[cfg(test)]
mod minetanki {
    use super::*;

    const ADAPTER: Adapter = Adapter {
        decls: "layout(location = 0) in vec3 e_pos;\nlayout(location = 1) in vec4 e_color;\n\
                layout(location = 2) in vec2 e_uv0;\nlayout(location = 3) in ivec2 e_uv1;\n\
                layout(location = 4) in ivec2 e_uv2;\nlayout(location = 5) in vec3 e_normal;\n\
                layout(location = 6) in float e_width;\n",
        attributes: &[
            ("Position", "e_pos"),
            ("Color", "e_color"),
            ("UV0", "e_uv0"),
            ("UV1", "e_uv1"),
            ("UV2", "e_uv2"),
            ("Normal", "e_normal"),
            ("LineWidth", "e_width"),
        ],
        vertex_index: QUAD_VERTEX_INDEX,
    };

    #[test]
    #[ignore = "needs the MineTanki pack and vanilla's shaders on disk"]
    fn minetanki_core_programs_compile() {
        let pack = std::env::var("MINETANKI_SHADERS").expect("MINETANKI_SHADERS");
        let vanilla = std::env::var("VANILLA_ASSETS").expect("VANILLA_ASSETS");
        let read = |id: &str| -> Option<String> {
            let (ns, path) = id.split_once(':')?;
            for root in [
                format!("{pack}/v104/assets"),
                format!("{pack}/scope/assets"),
                format!("{pack}/assets"),
                vanilla.clone(),
            ] {
                if let Ok(text) = std::fs::read_to_string(format!("{root}/{ns}/{path}")) {
                    return Some(text);
                }
            }
            None
        };
        let mut failures = Vec::new();
        for (name, defines) in [
            ("text", &[][..]),
            ("text", &[("IS_GRAYSCALE", "")][..]),
            ("gui", &[][..]),
            ("position_tex_color", &[][..]),
            ("item", &[][..]),
            ("rendertype_lines", &[][..]),
        ] {
            let load = |ext: &str| {
                let path = format!("minecraft:shaders/core/{name}.{ext}");
                let text = read(&path).unwrap_or_else(|| panic!("{path}"));
                expand_imports(&text, &path, &read).unwrap()
            };
            match compile_core(&load("vsh"), &load("fsh"), defines, ADAPTER) {
                Ok(p) => eprintln!(
                    "{name} {defines:?}: ok, samplers {:?}, blocks {:?}, extra {:?}",
                    p.samplers.iter().map(|s| &s.name).collect::<Vec<_>>(),
                    p.blocks,
                    p.extra_blocks
                ),
                Err(e) => failures.push(format!("{name} {defines:?}: {e}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    }
}
