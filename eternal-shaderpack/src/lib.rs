//! OptiFine/Iris-format shader packs: loading, option and directive parsing,
//! and translating their GLSL for Pomme's Vulkan renderer. Iris's behaviour
//! is the spec.
//!
//! How to add:
//! - **A `gbuffers_*` program**: its `Program` and fallback chain in
//!   `programs.rs` (Iris's order), and a `Geometry` with its vertex prelude in
//!   `prelude.rs`; the renderer side is `PackGeometry` in
//!   `eternal-render/src/renderer/pipelines/shaderpack.rs`.
//! - **A uniform**: `uniforms.rs`, filled per frame by the renderer.
//! - **A `shaders.properties` directive**: `directives.rs` or `properties.rs`.
//! - **A GLSL fix-up**: `glsl/translate.rs` (OpenGL GLSL to Vulkan GLSL).
//!
//! Test with `cargo test -p eternal-shaderpack`, then
//! `tests/ingame/world/shaderpack_*` scripts.

pub mod alpha_test;
pub mod block_ids;
pub mod compute; // Eternal: `*.csh` compute programs
pub mod core_shader; // Eternal: resource packs' core shader overrides
pub mod custom_textures; // Eternal: `texture.*` in shaders.properties
pub mod directives;
pub mod early_z; // Eternal: early depth tests for solid terrain
pub mod expr;
pub mod glsl;
pub mod images; // Eternal: `image.*` in shaders.properties
pub mod include;
pub mod options;
pub mod prelude;
pub mod preprocess;
pub mod programs;
pub mod properties;
pub mod settings;
pub mod source;
pub mod uniforms;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use alpha_test::AlphaTest;
use glsl::compile::{self, CompileError, ShaderStage};
use glsl::translate::{self, ProgramSource, TranslateError, Translated};
use include::IncludeError;
use prelude::{Geometry, Preludes, TerrainLighting};
use preprocess::Overrides;
use programs::Gbuffers;
use source::{PackSource, SourceError};
use uniforms::CustomUniforms;

/// Eternal: the highest `bufferObject.N` index plus one that a pack may
/// declare.
const MAX_BUFFER_OBJECTS: u32 = 64;

pub struct ShaderPack {
    pub name: String,
    source: PackSource,
    properties: BTreeMap<String, String>,
    dimensions: BTreeMap<String, String>,
    overrides: Overrides,
    /// The option and standard macros `shaders.properties` is read with.
    macros: BTreeMap<String, String>,
    pub custom_uniforms: CustomUniforms,
    /// `block.properties`, for terrain's `mc_Entity`.
    pub block_ids: Arc<block_ids::BlockIds>,
    /// Eternal: `entity.properties`' id for `name_tag`, which text reads as
    /// `entityId` as Iris sets it.
    name_tag_id: Option<i32>,
    /// Eternal: the `image.*` declarations, the storage images a program
    /// binds at their index (`glsl::translate::IMAGE_SET`).
    pub images: Vec<images::ImageDecl>,
}

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("{0}")]
    Source(#[from] SourceError),
    #[error("{program}: {error}")]
    Include {
        program: String,
        error: IncludeError,
    },
    #[error("{program}: {error}")]
    Translate {
        program: String,
        error: TranslateError,
    },
    #[error("{program}: {error}")]
    Compile {
        program: String,
        error: CompileError,
    },
}

/// A program's stages, ready to translate.
#[derive(Clone)]
pub struct ProgramText {
    /// The program's path below `shaders/`, without extension, e.g.
    /// `world0/gbuffers_terrain`.
    pub path: String,
    pub vertex: String,
    pub fragment: String,
    pub lighting: TerrainLighting,
    /// The pack's `alphaTest.<program>`, over the geometry's own.
    pub alpha_test: Option<AlphaTest>,
    /// Eternal: the pack's `image.*` declarations, which its image
    /// uniforms bind by.
    pub images: Vec<images::ImageDecl>,
    /// Eternal: the pack's `name_tag` entity id, `entityId` for text.
    pub name_tag_id: Option<i32>,
}

/// A compiled program: SPIR-V and the interface the renderer binds.
pub struct CompiledProgram {
    pub path: String,
    pub vertex: Vec<u32>,
    pub fragment: Vec<u32>,
    pub interface: Translated,
    /// The colortex indices its outputs write, from the active
    /// `DRAWBUFFERS` / `RENDERTARGETS` directive.
    pub draw_buffers: Option<Vec<u8>>,
    /// Both stages' source, for the `const` render-target settings.
    pub text: String,
}

impl ShaderPack {
    /// Opens the pack at `path` (a folder or zip), with the player's option
    /// overrides from `shaderpacks/<pack>.txt` beside it.
    pub fn open(path: &Path) -> Result<Self, PackError> {
        let source = PackSource::open(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let overrides = std::fs::read_to_string(path.with_file_name(format!("{name}.txt")))
            .map(|text| preprocess::parse_overrides(&text))
            .unwrap_or_default();
        let mut macros = options::macros(&options::discover(&source), &overrides);
        macros.extend(standard_macros());
        let read_properties = |file| {
            source
                .read(file)
                .map(|text| properties::parse_ordered(&properties::preprocess(&text, &macros)))
                .unwrap_or_default()
        };
        let ordered = read_properties("shaders.properties");
        let custom_uniforms = CustomUniforms::parse(&ordered);
        let dimensions = read_properties("dimension.properties")
            .into_iter()
            .collect();
        let block_ids = source
            .read("block.properties")
            .map_or_else(block_ids::BlockIds::legacy, |text| {
                block_ids::BlockIds::parse(&properties::preprocess(&text, &macros))
            });
        let name_tag_id = name_tag_id(&read_properties("entity.properties"));
        let images = images::parse(&ordered);
        if !images.is_empty() {
            tracing::info!("Shader pack {name}: {} custom images", images.len());
        }
        Ok(Self {
            name,
            source,
            images,
            properties: ordered.into_iter().collect(),
            dimensions,
            overrides,
            macros,
            custom_uniforms,
            block_ids: Arc::new(block_ids),
            name_tag_id,
        })
    }

    /// `name`'s program for `dimension` (e.g. `minecraft:overworld`): from
    /// the dimension's folder if the pack has one, as Iris uses it alone,
    /// else from the pack root; `None` if the pack lacks it or disables it.
    pub fn program(&self, dimension: &str, name: &str) -> Result<Option<ProgramText>, PackError> {
        let folder = properties::dimension_folder(&self.dimensions, dimension);
        let path = if self.source.has_folder(&folder) {
            format!("{folder}/{name}")
        } else {
            name.to_owned()
        };
        let exists = |ext| self.source.exists(&format!("{path}.{ext}"));
        if !exists("vsh") || !exists("fsh") || self.disabled(&path) {
            return Ok(None);
        }
        let expand = |file: String| {
            include::expand(&self.source, &file).map_err(|error| PackError::Include {
                program: path.clone(),
                error,
            })
        };
        let vertex = expand(format!("{path}.vsh"))?;
        let fragment = expand(format!("{path}.fsh"))?;
        Ok(Some(ProgramText {
            vertex: preprocess::prepare(&vertex, &self.overrides),
            fragment: preprocess::prepare(&fragment, &self.overrides),
            path,
            lighting: TerrainLighting {
                separate_ao: self.property_bool("separateAo", false),
                old_lighting: self.property_bool("oldLighting", false),
            },
            alpha_test: self
                .properties
                .get(&format!("alphaTest.{name}"))
                .and_then(|v| AlphaTest::parse(v)),
            images: self.images.clone(),
            name_tag_id: self.name_tag_id,
        }))
    }

    /// Eternal: the compute programs that run with `name` (`shadowcomp`,
    /// `deferred1`, ...): `name.csh`, then `name_a.csh` to `name_z.csh`, as
    /// Iris runs them, translated and compiled. A program that doesn't
    /// compile is left out with a warning.
    pub fn compute_programs(&self, dimension: &str, name: &str) -> Vec<compute::CompiledCompute> {
        let folder = properties::dimension_folder(&self.dimensions, dimension);
        let base = if self.source.has_folder(&folder) {
            format!("{folder}/{name}")
        } else {
            name.to_owned()
        };
        std::iter::once(base.clone())
            .chain(('a'..='z').map(|c| format!("{base}_{c}")))
            .filter(|path| self.source.exists(&format!("{path}.csh")) && !self.disabled(path))
            .filter_map(|path| {
                let text = include::expand(&self.source, &format!("{path}.csh"))
                    .map_err(|error| tracing::warn!("Shader pack {path}.csh: {error}"))
                    .ok()?;
                let text = preprocess::prepare(&text, &self.overrides);
                let mut compiled = compute::compile(&path, &text, &self.images)
                    .map_err(|error| tracing::warn!("Shader pack {path}.csh: {error}"))
                    .ok()?;
                // `indirect.<program> = <buffer> <offset>`.
                let program = path.rsplit('/').next().unwrap_or(&path);
                compiled.indirect = self.property(&format!("indirect.{program}")).and_then(|v| {
                    let mut parts = v.split_whitespace();
                    Some((
                        parts.next()?.parse().ok()?,
                        parts.next().unwrap_or("0").parse().ok()?,
                    ))
                });
                Some(compiled)
            })
            .collect()
    }

    /// `program` or the first program down its fallback chain the pack has.
    pub fn gbuffers(
        &self,
        dimension: &str,
        program: Gbuffers,
    ) -> Result<Option<ProgramText>, PackError> {
        let mut at = Some(program);
        while let Some(p) = at {
            if let Some(text) = self.program(dimension, p.name())? {
                return Ok(Some(text));
            }
            at = p.fallback();
        }
        Ok(None)
    }

    /// Eternal: a `shaders.properties` value, as read with the pack's options.
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }

    /// Eternal: Iris's `bufferObject.<n> = <bytes>` storage buffers, by
    /// index, with their size in bytes; `bufferObject.<n> = <bytes per
    /// pixel> true <x> <y>` scales with the screen (`extent`).
    pub fn buffer_objects(&self, width: u32, height: u32) -> BTreeMap<u32, u64> {
        self.properties
            .iter()
            .filter_map(|(key, value)| {
                let index: u32 = key.strip_prefix("bufferObject.")?.trim().parse().ok()?;
                // Eternal: one binding per index up to the highest, so
                // `bufferObject.4000000000` asked for four billion. Packs
                // use a handful.
                if index >= MAX_BUFFER_OBJECTS {
                    return None;
                }
                let mut parts = value.split_whitespace();
                let bytes: u64 = parts.next()?.parse().ok()?;
                let size = match parts.next() {
                    Some("true") => {
                        let x: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1.0);
                        let y: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1.0);
                        let pixels = (f64::from(width) * x).ceil() * (f64::from(height) * y).ceil();
                        bytes.saturating_mul(pixels as u64)
                    }
                    _ => bytes,
                };
                Some((index, size.max(16)))
            })
            .collect()
    }

    /// A `shaders.properties` switch, `default` when it's unset or not
    /// `true`/`false`.
    pub fn property_bool(&self, name: &str, default: bool) -> bool {
        self.properties
            .get(name)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(default)
    }

    /// `program.<path>.enabled` in `shaders.properties` reading false: a
    /// boolean expression over the pack's options, such as `!SSAO`.
    fn disabled(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        [path, name].iter().any(|p| {
            self.properties
                .get(&format!("program.{p}.enabled"))
                .is_some_and(|v| !properties::condition(v, &self.macros))
        })
    }
}

/// Translates `program` for `geometry`'s vertex format, a geometry program
/// alpha tested by `alpha_test` unless the pack overrides it.
fn translate(
    program: &ProgramText,
    geometry: Geometry,
    alpha_test: AlphaTest,
) -> Result<Translated, PackError> {
    let mut preludes = Preludes::new(geometry, program.lighting);
    if geometry == Geometry::Text
        && let Some(id) = program.name_tag_id
    {
        preludes = preludes.with_entity_id(id);
    }
    // Eternal: a line program on Iris's core-profile names widens its lines
    // itself, by vertex parity.
    let core_line = geometry == Geometry::Line
        && program.vertex.contains("vaPosition")
        && !program.vertex.contains("vec3 vaPosition");
    let renamed;
    let vertex = if core_line {
        preludes = preludes.with_core_line_names();
        renamed = program
            .vertex
            .replace("gl_VertexID", "pomme_line_vertex_id");
        renamed.as_str()
    } else {
        program.vertex.as_str()
    };
    let alpha_test = if geometry.is_geometry() {
        program.alpha_test.unwrap_or(alpha_test)
    } else {
        AlphaTest::OFF
    };
    translate::translate(
        ProgramSource {
            vertex,
            fragment: &program.fragment,
        },
        preludes.vertex(),
        preludes.fragment(),
        geometry.is_geometry(),
        alpha_test,
        &program.images,
    )
    .map_err(|error| PackError::Translate {
        program: program.path.clone(),
        error,
    })
}

/// Translates and compiles `program` for `geometry`'s vertex format.
pub fn compile(
    program: &ProgramText,
    geometry: Geometry,
    alpha_test: AlphaTest,
) -> Result<CompiledProgram, PackError> {
    let interface = translate(program, geometry, alpha_test)?;
    let compile_stage = |stage, source: &str| {
        compile::compile(stage, source).map_err(|error| PackError::Compile {
            program: program.path.clone(),
            error,
        })
    };
    Ok(CompiledProgram {
        path: program.path.clone(),
        vertex: compile_stage(ShaderStage::Vertex, &interface.vertex)?,
        fragment: compile_stage(ShaderStage::Fragment, &interface.fragment)?,
        draw_buffers: directives::draw_buffers(&interface.fragment),
        interface,
        text: {
            let macros = standard_macros();
            [&program.vertex, &program.fragment]
                .map(|stage| properties::preprocess(stage, &macros))
                .join("\n")
        },
    })
}

/// Iris's standard macros, by name.
fn standard_macros() -> BTreeMap<String, String> {
    preprocess::standard_macros().into_iter().collect()
}

/// What Iris runs as `final` when a pack has none: `colortex0` as it is.
pub fn copy_program() -> ProgramText {
    ProgramText {
        path: "final (built in)".to_owned(),
        vertex: "#version 120
varying vec2 texcoord;
void main() {
    gl_Position = ftransform();
    texcoord = gl_MultiTexCoord0.xy;
}
"
        .to_owned(),
        fragment: "#version 120
uniform sampler2D colortex0;
varying vec2 texcoord;
void main() {
    gl_FragColor = texture2D(colortex0, texcoord);
}
"
        .to_owned(),
        lighting: TerrainLighting::default(),
        alpha_test: None,
        images: Vec::new(),
        name_tag_id: None,
    }
}

/// The geometry a `gbuffers_*` program draws in milestone 1.
pub fn gbuffers_geometry(program: Gbuffers) -> Geometry {
    match program {
        Gbuffers::Entities | Gbuffers::EntitiesTrans | Gbuffers::SpiderEyes => Geometry::Entity,
        Gbuffers::Block => Geometry::BlockEntity,
        Gbuffers::DamagedBlock => Geometry::DamagedBlock,
        Gbuffers::Water => Geometry::Water,
        Gbuffers::SkyBasic | Gbuffers::SkyTextured => Geometry::Sky,
        Gbuffers::Particles | Gbuffers::ParticlesTrans => Geometry::Particle,
        Gbuffers::Weather => Geometry::Weather,
        Gbuffers::Line => Geometry::Line,
        Gbuffers::Clouds => Geometry::Clouds,
        Gbuffers::DhTerrain | Gbuffers::DhWater => Geometry::Distant,
        _ => Geometry::Terrain,
    }
}

#[cfg(test)]
mod entity_ids {
    use super::*;

    #[test]
    fn text_reads_the_name_tag_id_as_entity_id() {
        let entries = [
            ("entity.50004".to_owned(), "lightning_bolt".to_owned()),
            ("entity.50112".to_owned(), "minecraft:name_tag".to_owned()),
        ];
        assert_eq!(name_tag_id(&entries), Some(50112));
        let program = ProgramText {
            path: "gbuffers_entities_translucent".into(),
            vertex: "#version 120\nvoid main() { gl_Position = ftransform(); }\n".into(),
            fragment: "#version 120
uniform int entityId;
void main() { gl_FragData[0] = vec4(entityId == 50112 ? 1.0 : 0.0); }
"
            .into(),
            lighting: TerrainLighting::default(),
            alpha_test: None,
            images: Vec::new(),
            name_tag_id: Some(50112),
        };
        let compiled = compile(&program, Geometry::Text, AlphaTest::OFF).unwrap();
        assert!(
            compiled
                .interface
                .fragment
                .contains("pomme_entity_id = 50112;")
        );
        assert!(
            compiled
                .interface
                .uniforms
                .iter()
                .all(|u| u.name != "entityId")
        );
        let entity = compile(&program, Geometry::Entity, AlphaTest::OFF).unwrap();
        assert!(entity.interface.fragment.contains("pomme_entity_id = 0;"));
    }
}

#[cfg(test)]
mod corpus {
    //! `just shaderpack-corpus <dir>`: compiles every milestone-1 program of
    //! every pack in a local folder and reports which fail.

    use programs::Stage;

    use super::*;

    /// The programs milestone 1 draws with, and their geometry.
    fn milestone_programs(pack: &ShaderPack, dimension: &str) -> Vec<(ProgramText, Geometry)> {
        let mut out = Vec::new();
        for program in [
            Gbuffers::SkyBasic,
            Gbuffers::SkyTextured,
            Gbuffers::Terrain,
            Gbuffers::Water,
            Gbuffers::Entities,
            Gbuffers::EntitiesTrans,
            Gbuffers::SpiderEyes,
            Gbuffers::Block,
            Gbuffers::Particles,
            Gbuffers::ParticlesTrans,
            Gbuffers::DhTerrain,
            Gbuffers::DhWater,
            Gbuffers::Weather,
            Gbuffers::DamagedBlock,
            Gbuffers::Line,
            Gbuffers::Clouds,
        ] {
            match pack.gbuffers(dimension, program) {
                Ok(Some(text)) => out.push((text, gbuffers_geometry(program))),
                Ok(None) => {}
                Err(e) => println!("  LOAD {program:?}: {e}"),
            }
        }
        for stage in Stage::ALL {
            for name in stage.names() {
                if let Ok(Some(text)) = pack.program(dimension, &name) {
                    out.push((text, Geometry::FullScreen));
                }
            }
        }
        if let Ok(Some(text)) = pack.program(dimension, "final") {
            out.push((text, Geometry::Final));
        }
        if let Ok(Some(text)) = pack.program(dimension, "shadow") {
            for geometry in [
                Geometry::Terrain,
                Geometry::Entity,
                Geometry::BlockEntity,
                Geometry::Water,
            ] {
                out.push((text.clone(), geometry));
            }
        }
        out
    }

    #[test]
    #[ignore = "needs POMME_SHADERPACK_CORPUS"]
    fn compile_corpus() {
        let Ok(dir) = std::env::var("POMME_SHADERPACK_CORPUS") else {
            return;
        };
        let mut failed = 0;
        let mut total = 0;
        for entry in std::fs::read_dir(dir).expect("corpus folder").flatten() {
            let pack = match ShaderPack::open(&entry.path()) {
                Ok(pack) => pack,
                Err(e) => {
                    println!("{}: {e}", entry.path().display());
                    continue;
                }
            };
            println!("== {}", pack.name);
            let dimensions = [
                "minecraft:overworld",
                "minecraft:the_nether",
                "minecraft:the_end",
            ];
            for (text, geometry) in dimensions
                .into_iter()
                .flat_map(|dimension| milestone_programs(&pack, dimension))
            {
                total += 1;
                if let Ok(dump) = std::env::var("POMME_SHADERPACK_DUMP")
                    && let Ok(t) = translate(&text, geometry, AlphaTest::ONE_TENTH)
                {
                    let base = format!("{dump}/{}", text.path.replace('/', "_"));
                    std::fs::write(format!("{base}.vert"), &t.vertex).unwrap();
                    std::fs::write(format!("{base}.frag"), &t.fragment).unwrap();
                }
                match compile(&text, geometry, AlphaTest::ONE_TENTH) {
                    Ok(_) => println!("  ok   {}", text.path),
                    Err(e) => {
                        failed += 1;
                        let first = e
                            .to_string()
                            .lines()
                            .take(8)
                            .collect::<Vec<_>>()
                            .join("\n       ");
                        println!("  FAIL {first}");
                    }
                }
            }
        }
        println!("{} of {total} programs compiled", total - failed);
    }
}

#[cfg(any(test, feature = "test-util"))]
impl ShaderPack {
    /// A pack of empty programs at `files`, with `properties` (also for the
    /// client's tests, with the `test-util` feature).
    pub fn for_test(files: &[&str], properties: &[(&str, &str)]) -> Self {
        let empty = b"#version 120\nvoid main() {}\n";
        Self {
            name: "test".into(),
            images: Vec::new(),
            source: PackSource::Zip(
                files
                    .iter()
                    .map(|f| ((*f).to_owned(), empty.to_vec()))
                    .collect(),
            ),
            properties: properties
                .iter()
                .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            dimensions: BTreeMap::new(),
            overrides: Overrides::new(),
            macros: BTreeMap::new(),
            custom_uniforms: CustomUniforms::default(),
            block_ids: Arc::default(),
            name_tag_id: None,
        }
    }
}

/// Eternal: the `entity.<id>` whose entries name `name_tag`, Iris's id for
/// text.
fn name_tag_id(entries: &[(String, String)]) -> Option<i32> {
    entries.iter().find_map(|(key, value)| {
        let id = key.strip_prefix("entity.")?.parse().ok()?;
        value
            .split_whitespace()
            .any(|name| name == "name_tag" || name == "minecraft:name_tag")
            .then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_programs_read_the_render_stage() {
        let program = ProgramText {
            path: "gbuffers_skybasic".to_owned(),
            vertex: "#version 120
void main() { gl_Position = ftransform(); }
"
            .to_owned(),
            fragment: "#version 120
uniform int renderStage;
void main() { gl_FragData[0] = vec4(renderStage == 4 ? 1.0 : 0.0); }
"
            .to_owned(),
            lighting: TerrainLighting::default(),
            alpha_test: None,
            images: Vec::new(),
            name_tag_id: None,
        };
        let compiled = compile(&program, Geometry::Sky, AlphaTest::OFF).unwrap();
        assert!(
            compiled
                .interface
                .uniforms
                .iter()
                .all(|u| u.name != "renderStage")
        );
        assert_eq!(standard_macros()["MC_RENDER_STAGE_SUN"], "4");
    }

    #[test]
    fn particle_programs_read_their_vertices() {
        let program = ProgramText {
            path: "gbuffers_particles".to_owned(),
            vertex: "#version 120
varying vec4 color;
void main() {
    gl_Position = ftransform();
    color = gl_Color * (gl_TextureMatrix[1] * gl_MultiTexCoord1);
}
"
            .to_owned(),
            fragment: "#version 120
varying vec4 color;
uniform int renderStage;
void main() { gl_FragData[0] = renderStage == 19 ? color : vec4(0.0); }
"
            .to_owned(),
            lighting: TerrainLighting::default(),
            alpha_test: None,
            images: Vec::new(),
            name_tag_id: None,
        };
        compile(
            &program,
            gbuffers_geometry(Gbuffers::ParticlesTrans),
            AlphaTest::ONE_TENTH,
        )
        .unwrap();
        assert_eq!(standard_macros()["MC_RENDER_STAGE_PARTICLES"], "19");
    }

    #[test]
    fn target_settings_follow_the_active_branch() {
        let mut program = copy_program();
        program.fragment = program.fragment.replace(
            "void main",
            "#define HQ
#ifdef HQ
/*
const int colortex0Format = RGBA16F;
*/
             #else
/*
const int colortex0Format = RGBA8;
*/
#endif
void main",
        );
        let compiled = compile(&program, Geometry::Final, AlphaTest::OFF).unwrap();
        let mut settings = directives::TargetSettings::default();
        settings.read(&compiled.text);
        assert_eq!(settings.colortex.formats[&0], "RGBA16F");
    }

    #[test]
    fn a_dimension_folder_replaces_the_root() {
        let pack = ShaderPack::for_test(
            &[
                "composite.vsh",
                "composite.fsh",
                "final.vsh",
                "final.fsh",
                "world-1/final.vsh",
                "world-1/final.fsh",
            ],
            &[],
        );
        let path = |dimension, name| pack.program(dimension, name).unwrap().map(|p| p.path);
        assert_eq!(
            path("minecraft:the_nether", "final").as_deref(),
            Some("world-1/final")
        );
        // The Nether's folder has no composite, and Iris doesn't fall back.
        assert_eq!(path("minecraft:the_nether", "composite"), None);
        assert_eq!(
            path("minecraft:overworld", "composite").as_deref(),
            Some("composite")
        );
    }

    #[test]
    fn the_alpha_test_override_follows_the_loaded_program() {
        let pack = ShaderPack::for_test(
            &["gbuffers_textured_lit.vsh", "gbuffers_textured_lit.fsh"],
            &[
                ("alphaTest.gbuffers_particles", "GREATER 0.5"),
                ("alphaTest.gbuffers_textured_lit", "off"),
            ],
        );
        let text = pack
            .gbuffers("minecraft:overworld", Gbuffers::Particles)
            .unwrap()
            .unwrap();
        assert_eq!(text.alpha_test, Some(AlphaTest::OFF));
    }
}

/// Eternal: every program of each shader pack in the in-game test fixtures,
/// compiled as the game does; lists the ones that fail.
/// `cargo test -p eternal-shaderpack --lib fixture_packs -- --ignored
/// --nocapture`
#[cfg(test)]
mod fixture_packs {
    use super::*;

    #[test]
    #[ignore = "needs the packs in tests/ingame/fixtures/shaderpacks"]
    fn fixture_packs_compile() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/ingame/fixtures/shaderpacks");
        let mut failed = 0;
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(pack) = ShaderPack::open(&path) else {
                continue;
            };
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let mut ok = 0;
            use prelude::Geometry as G;
            let mut programs: Vec<(String, Geometry)> = [
                ("gbuffers_basic", G::Entity),
                ("gbuffers_textured", G::Particle),
                ("gbuffers_terrain", G::Terrain),
                ("gbuffers_water", G::Water),
                ("gbuffers_entities", G::Entity),
                ("gbuffers_block", G::BlockEntity),
                // Eternal: items read the entity program, cracks their own
                // or terrain's.
                ("gbuffers_entities", G::Item),
                ("gbuffers_damagedblock", G::DamagedBlock),
                ("gbuffers_terrain", G::DamagedBlock),
                ("gbuffers_skybasic", G::Sky),
                ("gbuffers_skytextured", G::Sky),
                ("shadow", G::Terrain),
                ("final", G::Final),
            ]
            .into_iter()
            .map(|(n, g)| (n.to_owned(), g))
            .collect();
            for stage in ["prepare", "deferred", "composite"] {
                for n in std::iter::once(String::new()).chain((1..=15).map(|i| i.to_string())) {
                    programs.push((format!("{stage}{n}"), G::FullScreen));
                }
            }
            for (program, geometry) in &programs {
                let Ok(Some(text)) = pack.program("", program) else {
                    continue;
                };
                match compile(&text, *geometry, AlphaTest::OFF) {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        failed += 1;
                        eprintln!("{name}: {program}: {}", first_lines(&e.to_string()));
                    }
                }
            }
            for stage in [
                "setup",
                "begin",
                "shadowcomp",
                "prepare",
                "deferred",
                "composite",
            ] {
                for n in std::iter::once(String::new()).chain((1..=15).map(|i| i.to_string())) {
                    let csh = format!("{stage}{n}");
                    ok += pack.compute_programs("", &csh).len();
                }
            }
            eprintln!("{name}: {ok} programs compiled");
        }
        eprintln!("{failed} failed");
    }

    fn first_lines(s: &str) -> String {
        s.lines().take(4).collect::<Vec<_>>().join(" | ")
    }
}
