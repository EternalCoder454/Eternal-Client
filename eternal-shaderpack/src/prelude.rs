//! The GLSL Pomme wraps around a pack stage: the `pomme_*` stand-ins for
//! OpenGL's built-ins (see `glsl::translate::builtin`), filled from Pomme's
//! own vertex formats before the pack's `main` runs.
//!
//! Packs render in OpenGL's conventions: a GL projection (clip z in -1..1,
//! which the vertex `main` remaps) and images stored bottom row first, so
//! `gl_FragCoord` and texture coordinates both count up from the bottom as
//! the pack expects. Only `final` flips onto the upright swapchain.

use super::glsl::translate::Prelude;
use super::preprocess::render_stage;
// Eternal: the client's terrain vertex layout, from the one file its mesher
// and build script also include.
mod packing {
    #![allow(dead_code)]
    include!("../../eternal-terrain/src/chunk/packing_consts.rs");
}
use packing::{POS_BIAS, POS_RANGE, SPRITE_BITS, TERRAIN_UV_BITS, TERRAIN_UV_FIXED_SCALE};

/// How a pack wants terrain's `gl_Color`, from `shaders.properties`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainLighting {
    /// `separateAo`: ambient occlusion in the alpha, not the colour.
    pub separate_ao: bool,
    /// `oldLighting`: vanilla's face shade kept, which Iris otherwise drops.
    pub old_lighting: bool,
}

/// The vertex formats a pack program can be fed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Geometry {
    /// `PackVertex` plus the section's `ChunkMeta`.
    Terrain,
    /// Terrain's translucent water, the same inputs.
    Water,
    /// `EntityVertex` plus the entity renderer's per-instance data.
    Entity,
    /// `EntityVertex` with the block-entity push constants.
    BlockEntity,
    /// Eternal: a dropped or thrown item's vertices (`ItemVertex`) with the
    /// block-entity push constants, at Iris's `ENTITIES` stage.
    Item,
    /// Eternal: the block-break cracks, `EntityVertex` with the block-entity
    /// push constants, at Iris's `DESTROY` stage.
    DamagedBlock,
    /// `SkyVertex` with the sky push block (`SkyPipeline::draws`).
    Sky,
    /// `ParticleVertex`: billboard corners, anchor-relative.
    Particle,
    /// Eternal: rain and snow columns, in `ParticleVertex`'s layout, at
    /// Iris's `RAIN_SNOW` stage.
    Weather,
    /// Eternal: lines (the block outline, chunk borders, hitboxes): each
    /// edge's corners with its direction and side, widened on screen after
    /// the pack's vertex shader as vanilla's `rendertype_lines` does, at
    /// Iris's `OUTLINE` stage.
    Line,
    /// Eternal: vanilla's cloud faces, one instance each, expanded to quads
    /// eye-relative, at Iris's `CLOUDS` stage.
    Clouds,
    /// Eternal: name tags and other world text (`WorldTextQuad`): quads,
    /// one an instance, anchor-relative, sampling one font page.
    Text,
    /// Eternal: distant terrain's 8-byte quads (`distant.vert`), for a
    /// pack's `dh_terrain` and `dh_water`: each face in its average colour,
    /// as Distant Horizons gives it, and nothing where the chunks drew.
    Distant,
    /// A full-screen triangle (`deferred`, `composite`).
    FullScreen,
    /// `final`, flipped onto the upright swapchain.
    Final,
}

/// Frame data the preludes read, set 0 binding 1; `PackFrame` on the Rust side.
const FRAME: &str = "
layout(std140, set = 0, binding = 1) uniform PommeFrame {
    mat4 pomme_view;
    mat4 pomme_projection;
    vec4 pomme_eye;
    ivec4 pomme_anchor;
    vec4 pomme_atlas_size;
    // x: fog start, y: fog end, in blocks; zw unused.
    vec4 pomme_fog;
    vec4 pomme_fog_color;
};
";

/// The built-in matrices, `renderStage` and `entityId`, both stages.
const MATRICES: &str = "
int pomme_render_stage;
int pomme_entity_id;
mat4 pomme_ModelViewMatrix;
mat4 pomme_ModelViewMatrixInverse;
mat4 pomme_ProjectionMatrix;
mat4 pomme_ProjectionMatrixInverse;
mat4 pomme_ModelViewProjectionMatrix;
mat3 pomme_NormalMatrix;
mat4 pomme_TextureMatrix[2];

// The fixed-function fog `gl_Fog` reported.
struct pomme_FogParameters {
    vec4 color;
    float density;
    float start;
    float end;
    float scale;
};
pomme_FogParameters pomme_Fog;

void pomme_matrices(mat4 model_view, mat4 projection) {
    pomme_ModelViewMatrix = model_view;
    pomme_ModelViewMatrixInverse = inverse(model_view);
    pomme_ProjectionMatrix = projection;
    pomme_ProjectionMatrixInverse = inverse(projection);
    pomme_ModelViewProjectionMatrix = projection * model_view;
    pomme_NormalMatrix = transpose(inverse(mat3(model_view)));
    pomme_TextureMatrix[0] = mat4(1.0);
    // OptiFine's lightmap matrix: 0..240 light coordinates to texel centres.
    pomme_TextureMatrix[1] = mat4(
        vec4(1.0 / 256.0, 0.0, 0.0, 0.0),
        vec4(0.0, 1.0 / 256.0, 0.0, 0.0),
        vec4(0.0, 0.0, 1.0 / 256.0, 0.0),
        vec4(1.0 / 32.0, 1.0 / 32.0, 1.0 / 32.0, 1.0));
    pomme_Fog = pomme_FogParameters(
        pomme_fog_color, 1.0, pomme_fog.x, pomme_fog.y, 1.0 / max(pomme_fog.y - pomme_fog.x, 1e-4));
}

// Iris's composite projection: the 0..1 square onto clip space.
const mat4 pomme_screen_projection = mat4(
    vec4(2.0, 0.0, 0.0, 0.0),
    vec4(0.0, 2.0, 0.0, 0.0),
    vec4(0.0, 0.0, 1.0, 0.0),
    vec4(-1.0, -1.0, 0.0, 1.0));
";

/// Built-in functions naga's GLSL frontend lacks, every stage. The mixed
/// `uint`/`int` `min`, `max` and `clamp` are what GLSL's implicit int-to-uint
/// conversion picks; naga calls them ambiguous (Solas: `max(id - 1, 1)`), and
/// an exact overload wins.
pub(crate) const POLYFILLS: &str = "
#ifndef POMME_GLSLANG
uint max(uint a, int b) { return max(a, uint(b)); }
uint max(int a, uint b) { return max(uint(a), b); }
uint min(uint a, int b) { return min(a, uint(b)); }
uint min(int a, uint b) { return min(uint(a), b); }
uint clamp(uint x, int a, int b) { return clamp(x, uint(a), uint(b)); }
#endif
float pomme_modf(float x, out float i) { i = trunc(x); return x - i; }
vec2 pomme_modf(vec2 x, out vec2 i) { i = trunc(x); return x - i; }
vec3 pomme_modf(vec3 x, out vec3 i) { i = trunc(x); return x - i; }
vec4 pomme_modf(vec4 x, out vec4 i) { i = trunc(x); return x - i; }
";

/// The vertex inputs' stand-ins.
const VERTEX_INPUTS: &str = "
vec4 pomme_Vertex;
vec3 pomme_Normal;
vec4 pomme_Color;
vec4 pomme_MultiTexCoord0;
vec4 pomme_MultiTexCoord1;
vec4 pomme_MultiTexCoord2;

vec4 pomme_ftransform() {
    return pomme_ModelViewProjectionMatrix * pomme_Vertex;
}

// Light lanes (`LightLevels::lane`): block + sky * 256, each 0..240.
vec4 pomme_light_coords(float lane) {
    return vec4(mod(lane, 256.0), floor(lane / 256.0), 0.0, 1.0);
}
";

/// The pack's `gl_Position` from GL clip space to Vulkan's 0..1 depth.
const GL_DEPTH: &str = "    gl_Position.z = (gl_Position.z + gl_Position.w) * 0.5;\n";

pub struct Preludes {
    vertex_decls: String,
    vertex_main: String,
    attributes: &'static [(&'static str, &'static str)],
    fragment_decls: String,
    fragment_main: String,
}

/// Eternal: Iris's core-profile names a line program may read undeclared
/// (`modelViewMatrix`, `projectionMatrix`, `vaPosition`, `vaNormal`,
/// `vaColor`), set from the line's vertex; `gl_VertexID`, renamed to
/// `pomme_line_vertex_id`, is even on the side the line widens toward.
const CORE_LINE_NAMES: &str = "
mat4 modelViewMatrix;
mat4 projectionMatrix;
vec3 vaPosition;
vec3 vaNormal;
vec4 vaColor;
int pomme_line_vertex_id;

void pomme_core_line_names() {
    modelViewMatrix = pomme_ModelViewMatrix;
    projectionMatrix = pomme_ProjectionMatrix;
    vaPosition = pomme_in_position;
    vaNormal = pomme_in_direction;
    vaColor = pomme_Color;
    pomme_line_vertex_id = pomme_in_side > 0.0 ? 0 : 1;
}
";

impl Preludes {
    /// Eternal: for a line program that widens its lines itself from Iris's
    /// core-profile names: those names, and no widening of ours on top.
    /// Eternal: `entityId` reads `id` in this program, as Iris sets it for
    /// what it draws (the pack's `name_tag` id for text).
    pub fn with_entity_id(mut self, id: i32) -> Self {
        let set = format!("    pomme_entity_id = {id};\n");
        self.vertex_main = self.vertex_main.replace(ENTITY_ID_UNSET, &set);
        self.fragment_main = self.fragment_main.replace(ENTITY_ID_UNSET, &set);
        self
    }

    pub fn with_core_line_names(mut self) -> Self {
        self.vertex_decls.push_str(CORE_LINE_NAMES);
        self.vertex_main = self.vertex_main.replace(LINE_WIDEN, "").replacen(
            "    pack_main();",
            "    pomme_core_line_names();\n    pack_main();",
            1,
        );
        self
    }
}

impl Geometry {
    /// Whether a `gbuffers_*` program draws it, rather than a full-screen pass.
    pub fn is_geometry(self) -> bool {
        !matches!(self, Self::FullScreen | Self::Final)
    }
}

impl Preludes {
    pub fn new(geometry: Geometry, lighting: TerrainLighting) -> Self {
        let (inputs, setup, model_view) = match geometry {
            Geometry::Terrain | Geometry::Water => {
                (terrain_inputs(), terrain_setup(lighting), "pomme_view")
            }
            Geometry::Entity => (
                ENTITY_INPUTS.to_owned(),
                ENTITY_SETUP.to_owned(),
                ENTITY_MODEL_VIEW,
            ),
            Geometry::BlockEntity | Geometry::DamagedBlock => (
                BLOCK_ENTITY_INPUTS.to_owned(),
                ENTITY_SETUP.to_owned(),
                ENTITY_MODEL_VIEW,
            ),
            Geometry::Item => (
                ITEM_INPUTS.to_owned(),
                ENTITY_SETUP.to_owned(),
                ENTITY_MODEL_VIEW,
            ),
            Geometry::Sky => (
                format!("{SKY_DRAW}{SKY_INPUTS}"),
                SKY_SETUP.to_owned(),
                "pomme_view * pomme_sky_pose",
            ),
            Geometry::Particle | Geometry::Weather => (
                PARTICLE_INPUTS.to_owned(),
                PARTICLE_SETUP.to_owned(),
                "pomme_view * pomme_eye_offset()",
            ),
            Geometry::Line => (
                LINE_INPUTS.to_owned(),
                LINE_SETUP.to_owned(),
                "pomme_view * pomme_eye_offset()",
            ),
            Geometry::Clouds => (
                CLOUD_INPUTS.to_owned(),
                CLOUD_SETUP.to_owned(),
                "pomme_view",
            ),
            Geometry::Text => (
                TEXT_INPUTS.to_owned(),
                TEXT_SETUP.to_owned(),
                "pomme_view * pomme_eye_offset()",
            ),
            Geometry::Distant => (
                DISTANT_INPUTS.replace("DISTANT_PUSH_BLOCK", DISTANT_PUSH),
                DISTANT_SETUP.to_owned(),
                "pomme_view",
            ),
            Geometry::FullScreen | Geometry::Final => {
                (String::new(), FULL_SCREEN_SETUP.to_owned(), "mat4(1.0)")
            }
        };
        let stage = match geometry {
            Geometry::Sky => "int(pomme_sky_stage)".to_owned(),
            other => render_stage(match other {
                // TODO: cutout terrain reads TERRAIN_CUTOUT.
                Geometry::Terrain => "TERRAIN_SOLID",
                Geometry::Water => "TERRAIN_TRANSLUCENT",
                Geometry::Entity | Geometry::Item | Geometry::Text => "ENTITIES",
                Geometry::DamagedBlock => "DESTROY",
                Geometry::BlockEntity => "BLOCK_ENTITIES",
                Geometry::Particle => "PARTICLES",
                Geometry::Weather => "RAIN_SNOW",
                Geometry::Line => "OUTLINE",
                Geometry::Clouds => "CLOUDS",
                _ => "NONE",
            })
            .to_string(),
        };
        let stage = format!("    pomme_render_stage = {stage};\n{ENTITY_ID_UNSET}");
        let distant_fragment = DISTANT_FRAGMENT_INPUTS.replace("DISTANT_PUSH_BLOCK", DISTANT_PUSH);
        let fragment_inputs = match geometry {
            Geometry::Sky => SKY_DRAW,
            Geometry::Distant => &distant_fragment,
            _ => "",
        };
        // Eternal: distant terrain only where the chunks drew nothing.
        let fragment_guard = if geometry == Geometry::Distant {
            DISTANT_FRAGMENT_GUARD
        } else {
            ""
        };
        let (fragment_view, projection) = if geometry == Geometry::Distant {
            ("pomme_view", "pomme_distant_projection")
        } else if geometry.is_geometry() {
            ("pomme_view", "pomme_projection")
        } else {
            ("mat4(1.0)", "pomme_screen_projection")
        };
        let flip = match geometry {
            Geometry::Final => "    gl_Position.y = -gl_Position.y;\n",
            // Eternal: the sky sits on the far plane, so it can draw after
            // opaque terrain and the depth test skips every pixel terrain
            // already covers (the sky writes no depth either way).
            Geometry::Sky => "    gl_Position.z = gl_Position.w;\n",
            _ => "",
        };
        // Eternal: a line widened to a quad on screen, in GL clip space.
        let widen = if geometry == Geometry::Line {
            LINE_WIDEN
        } else {
            ""
        };
        Self {
            vertex_decls: format!(
                "{FRAME}{MATRICES}{POLYFILLS}{VERTEX_INPUTS}{EYE_OFFSET}{inputs}{}",
                // Iris's value outside terrain programs.
                if matches!(geometry, Geometry::Terrain | Geometry::Water) {
                    ""
                } else {
                    "#define mc_chunkFade (-1.0)\n"
                }
            ),
            // Iris reads the lightmap coordinate as TexCoord2 too.
            vertex_main: format!(
                "\nvoid main() {{\n{stage}{setup}    pomme_MultiTexCoord2 = pomme_MultiTexCoord1;\n    pomme_matrices({model_view}, {projection});\n    pomme_attributes();\n    pack_main();\n{widen}{GL_DEPTH}{flip}}}\n"
            ),
            attributes: if matches!(geometry, Geometry::Terrain | Geometry::Water) {
                // Eternal: the tangent and sprite centre packs' parallax reads.
                &[
                    ("mc_Entity", "pomme_mc_Entity"),
                    ("at_tangent", "pomme_at_tangent"),
                    ("mc_midTexCoord", "pomme_mc_midTexCoord"),
                    ("at_midBlock", "pomme_calc_mid_block()"),
                    // Iris's `IRIS_FEATURE_FADE_VARIABLE`: how far the
                    // section has faded in (0-1).
                    ("mc_chunkFade", "pomme_mc_chunkFade"),
                ]
            } else {
                &[]
            },
            fragment_decls: format!("{FRAME}{MATRICES}{POLYFILLS}{fragment_inputs}"),
            fragment_main: format!(
                "\nvoid main() {{\n{stage}{fragment_guard}    pomme_matrices({fragment_view}, {projection});\n    pack_main();\n    pomme_alpha_test();\n}}\n"
            ),
        }
    }

    pub fn vertex(&self) -> Prelude<'_> {
        Prelude {
            decls: &self.vertex_decls,
            main: &self.vertex_main,
            attributes: self.attributes,
        }
    }

    pub fn fragment(&self) -> Prelude<'_> {
        Prelude {
            decls: &self.fragment_decls,
            main: &self.fragment_main,
            attributes: &[],
        }
    }
}

/// Eternal: `entityId` until [`Preludes::with_entity_id`] gives a draw its
/// own: 0, as Iris reads for none.
const ENTITY_ID_UNSET: &str = "    pomme_entity_id = 0;\n";

/// The translation from the render anchor to the eye: Pomme's positions are
/// anchor-relative, the pack's model-view matrix eye-relative.
const EYE_OFFSET: &str = "
mat4 pomme_eye_offset() {
    mat4 m = mat4(1.0);
    m[3] = vec4(-pomme_eye.xyz, 1.0);
    return m;
}
";

/// A terrain vertex's section origin and fade: the section meta the indirect
/// passes read per instance.
const TERRAIN_ORIGIN: &str = "
layout(location = 5) in ivec3 pomme_in_origin;
layout(location = 6) in float pomme_in_visibility;

vec3 pomme_section_origin() {
    return vec3(pomme_in_origin - pomme_anchor.xyz);
}
";

fn terrain_inputs() -> String {
    format!(
        "
const float POMME_POS_RANGE = {POS_RANGE:?};
const float POMME_POS_BIAS = {POS_BIAS:?};
const float POMME_UV_SCALE = {TERRAIN_UV_FIXED_SCALE:?};
const uint POMME_UV_BITS = {TERRAIN_UV_BITS}u;
const uint POMME_SPRITE_BITS = {SPRITE_BITS}u;

// Eternal: the vertex, read from its quad's record (`PackedQuad`) by
// `pomme_fetch_vertex`: the ambient occlusion and face shade (x, y), and the
// block state in `pomme_in_block`'s top half, which `mc_Entity` is looked up
// by.
vec2 pomme_in_pos_xy;
float pomme_in_pos_z;
uint pomme_in_uv;
uint pomme_in_sprite;
vec4 pomme_in_light_tint;
vec4 pomme_in_shade;
uint pomme_in_block;
vec4 pomme_mc_Entity;
vec4 pomme_at_tangent; // Eternal
vec4 pomme_mc_midTexCoord; // Eternal
vec4 pomme_at_midBlock; // Eternal
float pomme_mc_chunkFade; // Eternal
// Iris provides `mc_chunkFade` without the pack declaring it.
#define mc_chunkFade pomme_mc_chunkFade
{TERRAIN_ORIGIN}
// Level-0 sprite rectangles in atlas texels, as the atlas uploads them.
layout(std430, set = 2, binding = 0) readonly buffer PommeSprites {{
    uvec4 pomme_sprite_rects[];
}};

// Eternal: x the dimension's up-face shade, then each block state's packed
// `mc_Entity` (Iris's `(id + 1) << 1`, the low bit set for the fluid states
// only fluid quads take).
layout(std430, set = 2, binding = 1) readonly buffer PommeBlockStates {{
    vec4 pomme_block_header;
    uint pomme_block_states[];
}};

// Eternal: the arena's quad records (`PackedQuad`, 14 words a quad: two
// shared, then three per corner), which this vertex is read from, and whose
// four corners give Iris's `at_midBlock`: from the vertex to the centre of
// the block the quad belongs to.
layout(std430, set = 2, binding = 2) readonly buffer PommeArenaVertices {{
    uint pomme_arena_words[];
}};

void pomme_fetch_vertex() {{
    uint vertex = uint(gl_VertexIndex);
    uint quad = (vertex >> 2u) * 14u;
    uint corner = quad + 2u + (vertex & 3u) * 3u;
    uint r0 = pomme_arena_words[quad];
    uint r1 = pomme_arena_words[quad + 1u];
    uint a = pomme_arena_words[corner];
    uint b = pomme_arena_words[corner + 1u];
    pomme_in_uv = pomme_arena_words[corner + 2u];
    pomme_in_pos_xy = vec2(float(a & 0xFFFFu), float(a >> 16u)) / 65535.0;
    pomme_in_pos_z = float(b & 0xFFFFu) / 65535.0;
    pomme_in_sprite = r0 & 0xFFFFu;
    pomme_in_light_tint = vec4(
        float((b >> 16u) & 0xFFu),
        float(r1 & 0xFFu),
        float((r1 >> 8u) & 0xFFu),
        float((r1 >> 16u) & 0xFFu)) / 255.0;
    pomme_in_shade = vec4(float(b >> 24u), float(r1 >> 24u), 0.0, 0.0) / 255.0;
    pomme_in_block = r0 & 0xFFFF0000u;
}}

vec3 pomme_mid_block(vec3 local, vec3 normal, bool faced) {{
    uint quad = (uint(gl_VertexIndex) >> 2u) * 14u;
    vec3 sum = vec3(0.0);
    for (uint i = 0u; i < 4u; i++) {{
        uint w0 = pomme_arena_words[quad + 2u + i * 3u];
        uint w1 = pomme_arena_words[quad + 3u + i * 3u];
        sum += vec3(float(w0 & 0xFFFFu), float(w0 >> 16u), float(w1 & 0xFFFFu));
    }}
    vec3 centre = sum * (0.25 / 65535.0) * POMME_POS_RANGE - POMME_POS_BIAS;
    // A face on the block's side sits on its boundary: step inwards.
    vec3 block = floor(centre - (faced ? normal * 0.25 : vec3(0.0))) + 0.5;
    return (block - local) * 64.0;
}}

vec4 pomme_calc_mid_block() {{
    vec3 local = vec3(pomme_in_pos_xy, pomme_in_pos_z) * POMME_POS_RANGE - POMME_POS_BIAS;
    uint pomme_block_entry = pomme_block_states[pomme_in_block >> 16u];
    return vec4(
        pomme_mid_block(local, pomme_Normal, (pomme_in_sprite >> POMME_SPRITE_BITS) != 0u),
        float(pomme_block_entry >> 28u));
}}

// `Direction` order (down, up, north, south, west, east), after 0 = none.
const vec3 POMME_FACE_NORMALS[7] = vec3[7](
    vec3(0.0, 1.0, 0.0),
    vec3(0.0, -1.0, 0.0),
    vec3(0.0, 1.0, 0.0),
    vec3(0.0, 0.0, -1.0),
    vec3(0.0, 0.0, 1.0),
    vec3(-1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0));

// Eternal: the same order, each face's direction of increasing U.
const vec3 POMME_FACE_TANGENTS[7] = vec3[7](
    vec3(1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0),
    vec3(-1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0),
    vec3(0.0, 0.0, 1.0),
    vec3(0.0, 0.0, -1.0));
"
    )
}

const TERRAIN_SETUP: &str = "
    pomme_fetch_vertex();
    vec3 local = vec3(pomme_in_pos_xy, pomme_in_pos_z) * POMME_POS_RANGE - POMME_POS_BIAS;
    vec3 rel = pomme_section_origin() - pomme_eye.xyz + local;
    pomme_Vertex = vec4(rel, 1.0);
    uint sprite = pomme_in_sprite & ((1u << POMME_SPRITE_BITS) - 1u);
    pomme_Normal = POMME_FACE_NORMALS[min(pomme_in_sprite >> POMME_SPRITE_BITS, 6u)];
    uint mask = (1u << POMME_UV_BITS) - 1u;
    vec2 sprite_uv = vec2(pomme_in_uv & mask, (pomme_in_uv >> POMME_UV_BITS) & mask) / POMME_UV_SCALE;
    uvec4 rect = pomme_sprite_rects[sprite];
    vec2 atlas_uv = (vec2(rect.xy) + sprite_uv * vec2(rect.zw)) / pomme_atlas_size.xy;
    pomme_MultiTexCoord0 = vec4(atlas_uv, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(round(pomme_in_light_tint.r * 255.0), float(pomme_in_uv >> 24), 0.0, 1.0);
    // Eternal: Iris's `at_tangent` and `mc_midTexCoord`; a pack's nether portal
    // and parallax read them, and zeros sample outside the sprite.
    pomme_at_tangent = vec4(POMME_FACE_TANGENTS[min(pomme_in_sprite >> POMME_SPRITE_BITS, 6u)], 1.0);
    pomme_mc_midTexCoord = vec4((vec2(rect.xy) + vec2(rect.zw) * 0.5) / pomme_atlas_size.xy, 0.0, 1.0);
    // Iris's unpacking: the block id, then whether the quad is a fluid's.
    uint pomme_block_entry = pomme_block_states[pomme_in_block >> 16u];
    uint pomme_entity = pomme_block_entry & 0x0FFFFFFFu;
    bool pomme_fluid = (pomme_entity & 1u) != 0u;
    // Eternal: `at_midBlock` is computed lazily inside `pomme_attributes()` via
    // `pomme_calc_mid_block()` so terrain/shadow programs that don't declare it
    // skip the 4-corner SSBO loop entirely.
    pomme_mc_chunkFade = pomme_in_visibility;
    pomme_mc_Entity = vec4(float(int(pomme_entity >> 1u) - 1), float(pomme_entity & 1u), 0.0, 1.0);
    // Iris's face shade with directional shading off: the up face's, or 1 for
    // a fluid.
    float pomme_flat_shade = pomme_fluid ? 1.0 : pomme_block_header.x;
";

/// [`TERRAIN_SETUP`] and Iris's terrain colour: the tint, with the ambient
/// occlusion and face shade (the flat one unless `oldLighting`) multiplied
/// in, or in the alpha under `separateAo`.
fn terrain_setup(lighting: TerrainLighting) -> String {
    let shade = if lighting.old_lighting {
        "pomme_in_shade.x * pomme_in_shade.y"
    } else {
        "pomme_in_shade.x * pomme_flat_shade"
    };
    let color = if lighting.separate_ao {
        "vec4(pomme_in_light_tint.gba, pomme_shade)"
    } else {
        "vec4(pomme_in_light_tint.gba * pomme_shade, 1.0)"
    };
    format!("{TERRAIN_SETUP}    float pomme_shade = {shade};\n    pomme_Color = {color};\n")
}

/// The renderer's `INSTANCED_BUFFERS`: the mesh, then each instance's model
/// matrix as its top three rows (Eternal: entity transforms are affine, so the
/// bottom row isn't sent), tint, overlay and uv parameters.
const ENTITY_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec2 pomme_in_tex_coords;
layout(location = 2) in vec4 pomme_in_normal;
layout(location = 3) in vec4 pomme_in_model_row_0;
layout(location = 4) in vec4 pomme_in_model_row_1;
layout(location = 5) in vec4 pomme_in_model_row_2;
layout(location = 6) in vec4 pomme_in_tint;
layout(location = 7) in vec4 pomme_in_overlay;
layout(location = 8) in vec4 pomme_in_uv;

mat4 pomme_model() {
    return mat4(
        vec4(pomme_in_model_row_0.x, pomme_in_model_row_1.x, pomme_in_model_row_2.x, 0.0),
        vec4(pomme_in_model_row_0.y, pomme_in_model_row_1.y, pomme_in_model_row_2.y, 0.0),
        vec4(pomme_in_model_row_0.z, pomme_in_model_row_1.z, pomme_in_model_row_2.z, 0.0),
        vec4(pomme_in_model_row_0.w, pomme_in_model_row_1.w, pomme_in_model_row_2.w, 1.0));
}
";

const BLOCK_ENTITY_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec2 pomme_in_tex_coords;
layout(location = 2) in vec4 pomme_in_normal;

layout(push_constant) uniform PommeDraw {
    mat4 pomme_draw_model;
    vec4 pomme_in_tint;
    vec4 pomme_in_overlay;
    vec4 pomme_in_uv;
};

mat4 pomme_model() {
    return pomme_draw_model;
}
";

/// Eternal: `ItemVertex` (float UVs, the normal at location 3), with the
/// block-entity push constants.
const ITEM_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec2 pomme_in_tex_coords;
layout(location = 3) in vec4 pomme_in_normal;

layout(push_constant) uniform PommeDraw {
    mat4 pomme_draw_model;
    vec4 pomme_in_tint;
    vec4 pomme_in_overlay;
    vec4 pomme_in_uv;
};

mat4 pomme_model() {
    return pomme_draw_model;
}
";

/// An entity's model-view: `pomme_model()` reads the instance attributes or
/// the block-entity push constants.
const ENTITY_MODEL_VIEW: &str = "pomme_view * pomme_eye_offset() * pomme_model()";

const ENTITY_SETUP: &str = "
    pomme_Vertex = vec4(pomme_in_position, 1.0);
    pomme_Normal = pomme_in_normal.xyz;
    pomme_Color = pomme_in_tint;
    pomme_MultiTexCoord0 = vec4(pomme_in_tex_coords + pomme_in_uv.xy, 0.0, 1.0);
    // Emissive layers come unlit; Iris draws them full bright.
    pomme_MultiTexCoord1 = pomme_in_uv.w < 0.0
        ? vec4(240.0, 240.0, 0.0, 1.0)
        : pomme_light_coords(pomme_in_uv.w);
";

/// The sky push block, both stages: `SkyPush` on the Rust side.
const SKY_DRAW: &str = "
layout(push_constant) uniform PommeSky {
    mat4 pomme_sky_pose;
    vec4 pomme_sky_color;
    uint pomme_sky_stage;
};
";

const SKY_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec2 pomme_in_tex_coords;
";

// Vanilla's sky formats carry no normal or light; the sunset fan's
// vertex alpha ramps from its centre (`build_sunrise_fan`'s uv.x).
const SKY_SETUP: &str = "
    pomme_Vertex = vec4(pomme_in_position, 1.0);
    pomme_Normal = vec3(0.0, 0.0, 1.0);
    pomme_Color = pomme_sky_color;
    // MC_RENDER_STAGE_SUNSET
    if (pomme_sky_stage == 2u) {
        pomme_Color.a *= pomme_in_tex_coords.x;
    }
    pomme_MultiTexCoord0 = vec4(pomme_in_tex_coords, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(240.0, 240.0, 0.0, 1.0);
";

const PARTICLE_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec2 pomme_in_tex_coords;
layout(location = 2) in vec4 pomme_in_color;
layout(location = 3) in float pomme_in_light;
";

// Vanilla's particle format carries no normal.
/// Eternal: world text's quads, one an instance (`WorldTextQuad`): colour in
/// 16-bit channels, and `flags` holding the light as `sky << 4 | block` in
/// bits 18..26, bit 26 unlit, bit 28 a quad with its corners given.
const TEXT_INPUTS: &str = "
layout(location = 0) in vec3 pomme_in_corner;
layout(location = 1) in vec3 pomme_in_across;
layout(location = 2) in vec3 pomme_in_down;
layout(location = 3) in vec4 pomme_in_uv_rect;
layout(location = 4) in vec2 pomme_in_color_rg;
layout(location = 5) in vec2 pomme_in_color_ba;
layout(location = 6) in uint pomme_in_flags;
";
/// Eternal: the quad's corner (0..3, by the index buffer) placed as
/// `world_text.glsl` places it, the additions in the CPU's order.
const TEXT_SETUP: &str = "
    int pomme_text_corner = int(gl_VertexIndex) & 3;
    vec3 pomme_text_position;
    vec2 pomme_text_uv;
    if ((pomme_in_flags & (1u << 28)) != 0u) {
        if (pomme_text_corner == 0) {
            pomme_text_position = pomme_in_corner;
        } else if (pomme_text_corner == 1) {
            pomme_text_position = pomme_in_across;
        } else if (pomme_text_corner == 2) {
            pomme_text_position = pomme_in_uv_rect.xyz;
        } else {
            pomme_text_position = pomme_in_down;
        }
        pomme_text_uv = vec2(0.0, 0.0);
    } else {
        if (pomme_text_corner == 0) {
            pomme_text_position = pomme_in_corner;
        } else if (pomme_text_corner == 1) {
            pomme_text_position = pomme_in_corner + pomme_in_across;
        } else if (pomme_text_corner == 2) {
            pomme_text_position = (pomme_in_corner + pomme_in_across) + pomme_in_down;
        } else {
            pomme_text_position = pomme_in_corner + pomme_in_down;
        }
        pomme_text_uv = vec2(
            (pomme_text_corner == 1 || pomme_text_corner == 2) ? pomme_in_uv_rect.z : pomme_in_uv_rect.x,
            pomme_text_corner >= 2 ? pomme_in_uv_rect.w : pomme_in_uv_rect.y);
    }
    pomme_Vertex = vec4(pomme_text_position, 1.0);
    // Eternal: text faces whoever reads it, so its normal points at the eye.
    pomme_Normal = normalize(pomme_eye.xyz - pomme_text_position);
    pomme_Color = vec4(pomme_in_color_rg, pomme_in_color_ba);
    pomme_MultiTexCoord0 = vec4(pomme_text_uv, 0.0, 1.0);
    uint pomme_light_bits = (pomme_in_flags >> 18) & 0xFFu;
    pomme_MultiTexCoord1 = (pomme_in_flags & (1u << 26)) != 0u
        ? vec4(240.0, 240.0, 0.0, 1.0)
        : vec4(float(pomme_light_bits & 15u) * 16.0, float(pomme_light_bits >> 4) * 16.0, 0.0, 1.0);
";
const PARTICLE_SETUP: &str = "
    pomme_Vertex = vec4(pomme_in_position, 1.0);
    pomme_Normal = vec3(0.0, 0.0, 1.0);
    pomme_Color = pomme_in_color;
    pomme_MultiTexCoord0 = vec4(pomme_in_tex_coords, 0.0, 1.0);
    pomme_MultiTexCoord1 = pomme_light_coords(pomme_in_light);
";

/// Eternal: the line push block, both stages: `LinePush` on the Rust side.
const LINE_INPUTS: &str = "
layout(push_constant) uniform PommeLine {
    vec4 pomme_line_color;
    vec2 pomme_line_screen;
    float pomme_line_width;
};
layout(location = 0) in vec3 pomme_in_position;
layout(location = 1) in vec3 pomme_in_direction;
layout(location = 2) in float pomme_in_side;
";

const LINE_SETUP: &str = "
    pomme_Vertex = vec4(pomme_in_position, 1.0);
    pomme_Normal = pomme_in_direction;
    pomme_Color = pomme_line_color;
    pomme_MultiTexCoord0 = vec4(0.0, 0.0, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(240.0, 240.0, 0.0, 1.0);
";

/// Vanilla `rendertype_lines.vsh` on the pack's position: the edge's far
/// end through the same matrices, then the corner pushed sideways on
/// screen, pulled a little towards the eye as `VIEW_SHRINK` does.
const LINE_WIDEN: &str = "    {
        vec4 pomme_line_end = pomme_ModelViewProjectionMatrix * vec4(pomme_in_position + pomme_in_direction, 1.0);
        vec2 pomme_a = gl_Position.xy / gl_Position.w;
        vec2 pomme_b = pomme_line_end.xy / pomme_line_end.w;
        vec2 pomme_dir = normalize((pomme_b - pomme_a) * pomme_line_screen);
        vec2 pomme_offset = vec2(-pomme_dir.y, pomme_dir.x) * pomme_line_width / pomme_line_screen;
        if (pomme_offset.x < 0.0) {
            pomme_offset = -pomme_offset;
        }
        gl_Position.xy += pomme_offset * pomme_in_side * gl_Position.w;
        gl_Position.z -= 0.0005 * gl_Position.w;
    }
";

/// Eternal: the cloud push block (`CloudPush` on the Rust side) and a face
/// instance (`CloudFace`), as `clouds.vert` reads them.
const CLOUD_INPUTS: &str = "
layout(push_constant) uniform PommeCloud {
    vec4 pomme_cloud_tint;
    vec4 pomme_cloud_offset;
};
layout(location = 0) in ivec2 pomme_in_cell;
layout(location = 1) in uvec2 pomme_in_dir_flags;

const vec3 POMME_CLOUD_CORNERS[24] = vec3[](
    vec3(1, 0, 0), vec3(1, 0, 1), vec3(0, 0, 1), vec3(0, 0, 0),
    vec3(0, 1, 0), vec3(0, 1, 1), vec3(1, 1, 1), vec3(1, 1, 0),
    vec3(0, 0, 0), vec3(0, 1, 0), vec3(1, 1, 0), vec3(1, 0, 0),
    vec3(1, 0, 1), vec3(1, 1, 1), vec3(0, 1, 1), vec3(0, 0, 1),
    vec3(0, 0, 1), vec3(0, 1, 1), vec3(0, 1, 0), vec3(0, 0, 0),
    vec3(1, 0, 0), vec3(1, 1, 0), vec3(1, 1, 1), vec3(1, 0, 1));
const vec3 POMME_CLOUD_NORMALS[6] = vec3[](
    vec3(0, -1, 0), vec3(0, 1, 0), vec3(0, 0, -1),
    vec3(0, 0, 1), vec3(-1, 0, 0), vec3(1, 0, 0));
const float POMME_CLOUD_SHADES[6] = float[](0.7, 1.0, 0.8, 0.8, 0.9, 0.9);
const int POMME_CLOUD_QUAD[6] = int[](0, 1, 2, 0, 2, 3);
";

/// Vanilla `rendertype_clouds.vsh`: a 12 x 4 x 12 cell face, shaded by its
/// direction and tinted by the sky's cloud colour.
const CLOUD_SETUP: &str = "
    int pomme_dir = int(pomme_in_dir_flags.x);
    bool pomme_inside = (pomme_in_dir_flags.y & 16u) != 0u;
    bool pomme_top = (pomme_in_dir_flags.y & 32u) != 0u;
    int pomme_corner = POMME_CLOUD_QUAD[gl_VertexIndex];
    vec3 pomme_cell_corner =
        POMME_CLOUD_CORNERS[pomme_dir * 4 + (pomme_inside ? 3 - pomme_corner : pomme_corner)];
    vec3 pomme_cell = vec3(12.0, 4.0, 12.0);
    vec3 pomme_pos = (pomme_cell_corner + vec3(float(pomme_in_cell.x), 0.0, float(pomme_in_cell.y)))
        * pomme_cell + pomme_cloud_offset.xyz;
    pomme_Vertex = vec4(pomme_pos, 1.0);
    pomme_Normal = POMME_CLOUD_NORMALS[pomme_dir] * (pomme_inside ? -1.0 : 1.0);
    float pomme_shade = pomme_top ? 1.0 : POMME_CLOUD_SHADES[pomme_dir];
    pomme_Color = vec4(pomme_cloud_tint.rgb * pomme_shade, pomme_cloud_tint.a);
    pomme_MultiTexCoord0 = vec4(0.5, 0.5, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(240.0, 240.0, 0.0, 1.0);
";

/// Eternal: distant terrain's buffers (set 2, `DistantPackSet` on the Rust
/// side) and the camera's section (push constants), as `distant.vert` and
/// `distant_section.glsl` read them.
const DISTANT_INPUTS: &str = "
struct PommeDistantModel {
    uint face_data[6];
    uint flags;
    uint tint;
};
layout(std430, set = 2, binding = 0) readonly buffer PommeDistantQuads {
    uvec2 pomme_distant_quads[];
};
layout(std430, set = 2, binding = 1) readonly buffer PommeDistantModels {
    PommeDistantModel pomme_distant_models[];
};
layout(std430, set = 2, binding = 2) readonly buffer PommeDistantTints {
    uint pomme_distant_tints[];
};
layout(std430, set = 2, binding = 3) readonly buffer PommeDistantPositions {
    uvec2 pomme_distant_positions[];
};
layout(set = 2, binding = 4) uniform texture2D pomme_distant_atlas;
layout(set = 2, binding = 5) uniform sampler pomme_distant_sampler;
DISTANT_PUSH_BLOCK
// Distant Horizons' material id, which its programs read.
int pomme_dh_material;
#define dhMaterialId pomme_dh_material

uint pomme_distant_field(uvec2 quad, uint bits, uint shift) {
    uint word = shift < 32u ? quad.x : quad.y;
    return (word >> (shift & 31u)) & ((1u << bits) - 1u);
}

vec3 pomme_distant_swizzle(uint axis, vec3 data) {
    return axis == 0u ? data.xzy : (axis == 1u ? data : data.zxy);
}

ivec3 pomme_distant_lod_position(uvec2 pos) {
    int y = (int(pos.x) << 4) >> 24;
    int x = (int(pos.y) << 4) >> 8;
    int z = int((pos.x & ((1u << 20u) - 1u)) << 4u);
    z |= int(pos.y >> 28u);
    z <<= 8;
    z >>= 8;
    return ivec3(x, y, z);
}

// `Direction` order (down, up, north, south, west, east).
const vec3 POMME_DISTANT_NORMALS[6] = vec3[6](
    vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, -1.0),
    vec3(0.0, 0.0, 1.0), vec3(-1.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0));
";

/// Eternal: a distant quad's corner, eye-relative, as `distant.vert` places
/// it; its colour the face's average (the model atlas's 16-texel face at
/// last mip), tinted, with Distant Horizons' material by the model's tint.
const DISTANT_SETUP: &str = "
    uvec2 pomme_pos = pomme_distant_positions[gl_InstanceIndex];
    uint pomme_lod = pomme_pos.x >> 28u;
    ivec3 pomme_base = (pomme_distant_lod_position(pomme_pos) << pomme_lod) - pomme_distant_section.xyz;
    float pomme_scale = float(1u << pomme_lod);
    uvec2 pomme_quad = pomme_distant_quads[uint(gl_VertexIndex) >> 2u];
    uint pomme_corner = uint(gl_VertexIndex) & 3u;
    uint pomme_face = pomme_distant_field(pomme_quad, 3u, 0u);
    uint pomme_axis = pomme_face >> 1u;
    uint pomme_model_id = pomme_distant_field(pomme_quad, 6u, 26u) | pomme_distant_field(pomme_quad, 14u, 32u) << 6u;
    PommeDistantModel pomme_model = pomme_distant_models[pomme_model_id];
    uint pomme_face_data = pomme_model.face_data[pomme_face];
    vec2 pomme_size = vec2(pomme_distant_field(pomme_quad, 4u, 3u), pomme_distant_field(pomme_quad, 4u, 7u)) + 1.0;
    vec4 pomme_bounds = vec4(pomme_face_data & 0xFu, pomme_face_data >> 4u & 0xFu,
        pomme_face_data >> 8u & 0xFu, pomme_face_data >> 12u & 0xFu) / 16.0
        + vec4(0.0, 1.0 / 16.0, 0.0, 1.0 / 16.0);
    pomme_bounds.xz -= 0.00005;
    pomme_bounds.yw -= pomme_bounds.xz;
    uint pomme_inset = pomme_face_data >> 16u & 63u;
    pomme_inset += uint(pomme_inset == 63u);
    float pomme_depth = float(pomme_inset) / 64.0;
    vec3 pomme_start = vec3(pomme_distant_field(pomme_quad, 5u, 21u), pomme_distant_field(pomme_quad, 5u, 16u),
        pomme_distant_field(pomme_quad, 5u, 11u));
    pomme_start += pomme_distant_swizzle(pomme_axis,
        vec3(pomme_bounds.xz, mix(pomme_depth, 1.0 - pomme_depth, float(pomme_face & 1u))));
    vec2 pomme_extent = pomme_bounds.yw + pomme_size - 1.0;
    vec2 pomme_mask = vec2(pomme_corner >> 1u & 1u, pomme_corner & 1u);
    vec3 pomme_point = vec3(pomme_base << 5)
        + (pomme_start + pomme_distant_swizzle(pomme_axis, vec3(pomme_extent * pomme_mask, 0.0))) * pomme_scale;
    pomme_Vertex = vec4(pomme_point - pomme_distant_sub.xyz, 1.0);
    pomme_Normal = POMME_DISTANT_NORMALS[min(pomme_face, 5u)];

    // The face's average (its 2 x 2 last mip, filtered at the centre):
    // models.rs lays each model's six faces two rows of
    // three 16-texel squares in a 48 x 32 tile, 64 tiles a row.
    vec2 pomme_atlas_size = vec2(64.0 * 48.0, 32.0 * 32.0);
    vec2 pomme_face_origin = vec2(pomme_model_id % 64u, pomme_model_id / 64u) * vec2(48.0, 32.0)
        + vec2(pomme_face >> 1u, pomme_face & 1u) * 16.0;
    vec3 pomme_albedo = textureLod(sampler2D(pomme_distant_atlas, pomme_distant_sampler),
        (pomme_face_origin + 8.0) / pomme_atlas_size, 3.0).rgb;
    uint pomme_tint = pomme_model.tint;
    bool pomme_biome = (pomme_model.flags & 2u) != 0u;
    if (pomme_biome) {
        pomme_tint = pomme_distant_tints[pomme_tint * 512u + pomme_distant_field(pomme_quad, 9u, 46u)];
    }
    // Tint state 2 tints the whole face, 1 only its grey texels (a grass
    // block's side): the average tints when it is grey.
    uint pomme_tint_state = pomme_face_data >> 24u & 3u;
    float pomme_grey = 1.0 - step(0.08, max(max(pomme_albedo.r, pomme_albedo.g), pomme_albedo.b)
        - min(min(pomme_albedo.r, pomme_albedo.g), pomme_albedo.b));
    if (pomme_tint_state == 2u || (pomme_tint_state == 1u && pomme_grey > 0.5)) {
        pomme_albedo *= unpackUnorm4x8(pomme_tint).rgb;
    }
    pomme_Color = vec4(pomme_albedo, 1.0);
    // The quad's light: block high nibble, sky low, to 0..240 coordinates.
    uint pomme_light = pomme_distant_field(pomme_quad, 8u, 55u);
    pomme_MultiTexCoord0 = vec4(0.5, 0.5, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(float(pomme_light >> 4u) * 16.0, float(pomme_light & 0xFu) * 16.0, 0.0, 1.0);
    // The biome tint kind (`ModelTint`: grass, foliage, dry foliage, water)
    // gives Distant Horizons' material; translucent models are water too.
    uint pomme_kind = pomme_model.tint;
    if (pomme_biome && pomme_kind == 3u || (pomme_model.flags & 4u) != 0u) {
        pomme_dh_material = 12;
    } else if (pomme_biome && pomme_kind == 0u) {
        pomme_dh_material = 13;
    } else if (pomme_biome) {
        pomme_dh_material = 1;
    } else if ((pomme_light >> 4u) >= 14u) {
        pomme_dh_material = 15;
    } else {
        pomme_dh_material = 2;
    }
";

/// Eternal: distant terrain's push constants, both stages: its projection
/// (`dhProjection`, out to its far plane), the camera's 32-block section and
/// its place within it.
const DISTANT_PUSH: &str = "
layout(push_constant) uniform PommeDistant {
    mat4 pomme_distant_projection;
    ivec4 pomme_distant_section;
    vec4 pomme_distant_sub;
};
";

/// Eternal: the frame's depth after the chunks, to leave their pixels to
/// them.
const DISTANT_FRAGMENT_INPUTS: &str = "DISTANT_PUSH_BLOCK
layout(set = 2, binding = 6) uniform texture2D pomme_distant_chunk_depth;
layout(set = 2, binding = 7) uniform sampler pomme_distant_depth_sampler;
";

const DISTANT_FRAGMENT_GUARD: &str = "    if (texelFetch(sampler2D(pomme_distant_chunk_depth, pomme_distant_depth_sampler), ivec2(gl_FragCoord.xy), 0).r < 1.0) {
        discard;
    }
";

const FULL_SCREEN_SETUP: &str = "
    vec2 uv = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    pomme_Vertex = vec4(uv, 0.0, 1.0);
    pomme_Normal = vec3(0.0, 0.0, 1.0);
    pomme_Color = vec4(1.0);
    pomme_MultiTexCoord0 = vec4(uv, 0.0, 1.0);
    pomme_MultiTexCoord1 = vec4(240.0, 240.0, 0.0, 1.0);
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_colour_follows_the_packs_lighting() {
        let color = |separate_ao, old_lighting| {
            let lighting = TerrainLighting {
                separate_ao,
                old_lighting,
            };
            Preludes::new(Geometry::Terrain, lighting).vertex_main
        };
        assert!(color(false, false).contains("pomme_in_shade.x * pomme_flat_shade;"));
        assert!(color(false, false).contains("pomme_in_light_tint.gba * pomme_shade, 1.0)"));
        assert!(color(true, false).contains("vec4(pomme_in_light_tint.gba, pomme_shade)"));
        assert!(color(false, true).contains("pomme_in_shade.x * pomme_in_shade.y"));
    }
}
