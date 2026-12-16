//! Rewrites a pack program's OpenGL-style GLSL into Vulkan GLSL 450 that naga
//! accepts, Iris's `TransformPatcher` in spirit: built-ins become prelude
//! globals, varyings get matching locations, loose uniforms gather into one
//! block, and combined samplers split into texture + sampler bindings.

use std::collections::{BTreeMap, BTreeSet};

use glsl_lang::ast::{
    self, ExprData, ExternalDeclarationData, FunIdentifierData, InterpolationQualifierData,
    LayoutQualifierSpecData, StorageQualifierData, TypeQualifierSpecData,
    TypeSpecifierNonArrayData,
};
use glsl_lang::parse::DefaultParse;
use glsl_lang::transpiler::glsl::{
    FormattingState, show_array_spec, show_translation_unit, show_type_specifier,
};
use glsl_lang::visitor::{HostMut, Visit, VisitorMut};

use super::compile::ShaderStage;
use crate::alpha_test::AlphaTest;

/// The pack's uniforms block, set 0 binding 0; the prelude's frame data is
/// binding 1.
const UNIFORM_SET: u32 = 0;
/// The pack's samplers: texture `2n`, sampler `2n + 1`.
pub const SAMPLER_SET: u32 = 1;
/// A geometry program's albedo texture (`gtexture`, `texture` or `tex`),
/// texture at 0 and sampler at 1: the renderer swaps it per draw.
pub const ALBEDO_SET: u32 = 3;
/// The albedo texture's names in a geometry program.
const ALBEDO_NAMES: &[&str] = &["gtexture", "texture", "tex"];
/// Eternal: the pack's storage images (`image.*`), each at its index among
/// the pack's declarations, so every program shares one layout.
pub const IMAGE_SET: u32 = 4;

/// Eternal: the pack's storage buffers (`bufferObject.<n>`), each at its
/// index `n`, the `binding` its `buffer` blocks give.
pub const BUFFER_SET: u32 = 5;

/// Eternal: moves every `buffer` block to [`BUFFER_SET`], at its own
/// binding; returns those bindings. A block without one stays as written.
fn place_buffer_blocks(tu: &mut ast::TranslationUnit) -> BTreeSet<u32> {
    use ast::{DeclarationData, LayoutQualifierSpecData as L};
    let mut bindings = BTreeSet::new();
    for decl in &mut tu.0 {
        let ExternalDeclarationData::Declaration(d) = &mut decl.content else {
            continue;
        };
        let DeclarationData::Block(block) = &mut d.content else {
            continue;
        };
        let qualifiers = &mut block.content.qualifier.content.qualifiers;
        let is_buffer = qualifiers.iter().any(|q| {
            matches!(&q.content, TypeQualifierSpecData::Storage(s)
                if s.content == StorageQualifierData::Buffer)
        });
        if !is_buffer {
            continue;
        }
        for q in qualifiers.iter_mut() {
            let TypeQualifierSpecData::Layout(layout) = &mut q.content else {
                continue;
            };
            let ids = &mut layout.content.ids;
            let binding = ids.iter().find_map(|id| match &id.content {
                L::Identifier(name, Some(value)) if name.0.as_str() == "binding" => {
                    match &value.content {
                        ExprData::IntConst(n) => u32::try_from(*n).ok(),
                        ExprData::UIntConst(n) => Some(*n),
                        _ => None,
                    }
                }
                _ => None,
            });
            let Some(binding) = binding else {
                continue;
            };
            ids.retain(
                |id| !matches!(&id.content, L::Identifier(name, _) if name.0.as_str() == "set"),
            );
            ids.push(
                L::Identifier(
                    ast::IdentifierData::from("set").into(),
                    Some(Box::new(ExprData::IntConst(BUFFER_SET as i32).into())),
                )
                .into(),
            );
            bindings.insert(binding);
        }
    }
    bindings
}

/// Eternal: the storage formats a `layout(...)` qualifier and naga take, as
/// `shaders.properties` spells them.
const IMAGE_FORMATS: &[&str] = &[
    "r8",
    "r8_snorm",
    "r8ui",
    "r8i",
    "rg8",
    "rg8_snorm",
    "rg8ui",
    "rg8i",
    "rgba8",
    "rgba8_snorm",
    "rgba8ui",
    "rgba8i",
    "r16",
    "r16_snorm",
    "r16ui",
    "r16i",
    "r16f",
    "rg16",
    "rg16_snorm",
    "rg16ui",
    "rg16i",
    "rg16f",
    "rgba16",
    "rgba16_snorm",
    "rgba16ui",
    "rgba16i",
    "rgba16f",
    "r32ui",
    "r32i",
    "r32f",
    "rg32ui",
    "rg32i",
    "rg32f",
    "rgba32ui",
    "rgba32i",
    "rgba32f",
    "rgb10_a2",
    "rgb10_a2ui",
    "r11f_g11f_b10f",
];

/// One stage's GLSL, already preprocessed.
pub struct ProgramSource<'a> {
    pub vertex: &'a str,
    pub fragment: &'a str,
}

/// What Pomme supplies around a pack stage: `decls` before the pack's code
/// (the `pomme_*` built-ins), `main` after it, calling `pack_main()`.
#[derive(Clone, Copy)]
pub struct Prelude<'a> {
    pub decls: &'a str,
    pub main: &'a str,
    /// The pack attributes this geometry feeds, as GLSL expressions; the
    /// rest read their defaults.
    pub attributes: &'a [(&'a str, &'a str)],
}

/// A loose uniform the pack declared, at its std140 offset in the block.
#[derive(Clone, Debug, PartialEq)]
pub struct Uniform {
    pub name: String,
    pub ty: UniformType,
    /// Array length, 1 when not an array.
    pub count: u32,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UniformType {
    Float,
    Int,
    UInt,
    /// Stored as an `int`: SPIR-V has no bool in uniform blocks.
    Bool,
    Vec2,
    Vec3,
    Vec4,
    IVec2,
    IVec3,
    IVec4,
    Mat2,
    Mat3,
    Mat4,
}

impl UniformType {
    fn of(ty: &TypeSpecifierNonArrayData) -> Option<Self> {
        use TypeSpecifierNonArrayData as T;
        Some(match ty {
            T::Float => Self::Float,
            T::Int => Self::Int,
            T::UInt => Self::UInt,
            T::Bool => Self::Bool,
            T::Vec2 => Self::Vec2,
            T::Vec3 => Self::Vec3,
            T::Vec4 => Self::Vec4,
            T::IVec2 => Self::IVec2,
            T::IVec3 => Self::IVec3,
            T::IVec4 => Self::IVec4,
            T::Mat2 => Self::Mat2,
            T::Mat3 => Self::Mat3,
            T::Mat4 => Self::Mat4,
            _ => return None,
        })
    }

    fn glsl(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Int | Self::Bool => "int",
            Self::UInt => "uint",
            Self::Vec2 => "vec2",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::IVec2 => "ivec2",
            Self::IVec3 => "ivec3",
            Self::IVec4 => "ivec4",
            Self::Mat2 => "mat2",
            Self::Mat3 => "mat3",
            Self::Mat4 => "mat4",
        }
    }

    /// std140 (alignment, size) of one element outside an array.
    fn std140(self) -> (u32, u32) {
        match self {
            Self::Float | Self::Int | Self::UInt | Self::Bool => (4, 4),
            Self::Vec2 | Self::IVec2 => (8, 8),
            Self::Vec3 | Self::IVec3 => (16, 12),
            Self::Vec4 | Self::IVec4 => (16, 16),
            Self::Mat2 => (16, 32),
            Self::Mat3 => (16, 48),
            Self::Mat4 => (16, 64),
        }
    }
}

/// A combined sampler the pack declared, split into a texture at `binding`
/// and a sampler at `binding + 1` in [`SAMPLER_SET`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub name: String,
    pub kind: SamplerKind,
    pub binding: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerKind {
    Tex2D,
    Tex2DShadow,
    Tex2DArray,
    Tex3D,
    Cube,
    ITex2D,
    UTex2D,
    // Eternal: 3D integer samplers, for Iris custom images read by name.
    ITex3D,
    UTex3D,
}

impl SamplerKind {
    fn of(ty: &TypeSpecifierNonArrayData) -> Option<Self> {
        use TypeSpecifierNonArrayData as T;
        Some(match ty {
            T::Sampler2D => Self::Tex2D,
            T::Sampler2DShadow => Self::Tex2DShadow,
            T::Sampler2DArray => Self::Tex2DArray,
            T::Sampler3D => Self::Tex3D,
            T::SamplerCube => Self::Cube,
            T::ISampler2D => Self::ITex2D,
            T::USampler2D => Self::UTex2D,
            T::ISampler3D => Self::ITex3D,
            T::USampler3D => Self::UTex3D,
            _ => return None,
        })
    }

    /// (texture type, sampler type, combined constructor).
    fn glsl(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Tex2D => ("texture2D", "sampler", "sampler2D"),
            Self::Tex2DShadow => ("texture2D", "samplerShadow", "sampler2DShadow"),
            Self::Tex2DArray => ("texture2DArray", "sampler", "sampler2DArray"),
            Self::Tex3D => ("texture3D", "sampler", "sampler3D"),
            Self::Cube => ("textureCube", "sampler", "samplerCube"),
            Self::ITex2D => ("itexture2D", "sampler", "isampler2D"),
            Self::UTex2D => ("utexture2D", "sampler", "usampler2D"),
            Self::ITex3D => ("itexture3D", "sampler", "isampler3D"),
            Self::UTex3D => ("utexture3D", "sampler", "usampler3D"),
        }
    }
}

/// Eternal: the element type of an Iris custom image uniform. Images aren't
/// backed by storage yet (see docs/eternal/shaderpacks.md, "Custom images"):
/// each one becomes a constant of its element type, `imageLoad` reads zero from
/// it and `imageStore` does nothing, so a pack that only uses them as an
/// optional extra (voxel lighting) still runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImageKind {
    Float,
    Int,
    UInt,
}

impl ImageKind {
    /// The GLSL type's name (`uimage3D`).
    fn type_name(ty: &TypeSpecifierNonArrayData) -> Option<&'static str> {
        use TypeSpecifierNonArrayData as T;
        Some(match ty {
            T::Image2D => "image2D",
            T::Image3D => "image3D",
            T::IImage2D => "iimage2D",
            T::IImage3D => "iimage3D",
            T::UImage2D => "uimage2D",
            T::UImage3D => "uimage3D",
            _ => return None,
        })
    }

    fn of(ty: &TypeSpecifierNonArrayData) -> Option<Self> {
        use TypeSpecifierNonArrayData as T;
        Some(match ty {
            T::Image2D | T::Image3D => Self::Float,
            T::IImage2D | T::IImage3D => Self::Int,
            T::UImage2D | T::UImage3D => Self::UInt,
            _ => return None,
        })
    }

    /// The scalar type standing in for the image.
    fn stand_in(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Int => "int",
            Self::UInt => "uint",
        }
    }

    /// The stand-in's declaration and the `imageLoad` / `imageStore`
    /// overloads taking it.
    fn stubs(self, names: &[&str]) -> String {
        let (scalar, vec4) = (
            self.stand_in(),
            match self {
                Self::Float => "vec4",
                Self::Int => "ivec4",
                Self::UInt => "uvec4",
            },
        );
        let zero = match self {
            Self::Float => "0.0",
            Self::Int => "0",
            Self::UInt => "0u",
        };
        let mut out = String::new();
        for name in names {
            out.push_str(&format!("const {scalar} {name} = {zero};\n"));
        }
        for coord in ["ivec2", "ivec3"] {
            out.push_str(&format!(
                "{vec4} imageLoad({scalar} i, {coord} p) {{ return {vec4}(0); }}\n\
                 void imageStore({scalar} i, {coord} p, {vec4} v) {{}}\n"
            ));
        }
        out
    }
}

/// The translated program and the interface the renderer binds.
#[derive(Debug)]
pub struct Translated {
    pub vertex: String,
    pub fragment: String,
    pub uniforms: Vec<Uniform>,
    /// The uniforms block's std140 size, at least 16.
    pub uniform_size: u32,
    pub samplers: Vec<Sampler>,
    /// Fragment outputs, as `location` indices `0..outputs`.
    pub outputs: u32,
    /// Eternal: whether the program binds the pack's storage images
    /// ([`IMAGE_SET`]).
    pub uses_images: bool,
    /// Eternal: the pack storage buffers its `buffer` blocks bind
    /// ([`BUFFER_SET`]), by index.
    pub buffers: BTreeSet<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum TranslateError {
    #[error("{stage:?} shader doesn't parse: {message}")]
    Parse { stage: ShaderStage, message: String },
    #[error("{0}")]
    Unsupported(String),
}

/// Words the GLSL 4.50 lexer reserves that older packs use as plain names;
/// renamed in the source before parsing. The interpolation qualifiers aren't
/// here, since newer packs use them as qualifiers.
const RESERVED: &[&str] = &[
    "sample",
    "patch",
    "subroutine",
    "input",
    "output",
    "common",
    "partition",
    "active",
    "filter",
    "resource",
];

/// Pack-visible built-ins and the prelude globals that stand in for them.
fn builtin(name: &str) -> Option<&'static str> {
    Some(match name {
        "gl_Vertex" => "pomme_Vertex",
        "gl_Normal" => "pomme_Normal",
        "gl_Color" => "pomme_Color",
        "gl_MultiTexCoord0" => "pomme_MultiTexCoord0",
        "gl_MultiTexCoord1" => "pomme_MultiTexCoord1",
        "gl_MultiTexCoord2" => "pomme_MultiTexCoord2",
        "gl_ModelViewMatrix" => "pomme_ModelViewMatrix",
        "gl_ModelViewMatrixInverse" => "pomme_ModelViewMatrixInverse",
        "gl_ProjectionMatrix" => "pomme_ProjectionMatrix",
        "gl_ProjectionMatrixInverse" => "pomme_ProjectionMatrixInverse",
        "gl_ModelViewProjectionMatrix" => "pomme_ModelViewProjectionMatrix",
        "gl_NormalMatrix" => "pomme_NormalMatrix",
        "gl_TextureMatrix" => "pomme_TextureMatrix",
        "gl_FogFragCoord" => "pomme_FogFragCoord",
        "gl_FrontColor" => "pomme_FrontColor",
        "gl_TexCoord" => "pomme_TexCoord",
        "gl_Fog" => "pomme_Fog",
        "gl_FragColor" => "pomme_FragData0",
        "renderStage" => "pomme_render_stage",
        // Eternal: set per geometry, as `renderStage` is.
        "entityId" => "pomme_entity_id",
        "ftransform" => "pomme_ftransform",
        // naga's GLSL frontend lacks `modf`; the preludes polyfill it.
        "modf" => "pomme_modf",
        _ => return None,
    })
}

/// Pre-4.0 texture functions and their 4.50 names.
fn texture_function(name: &str) -> Option<&'static str> {
    Some(match name {
        "texture2D" | "texture3D" | "textureCube" | "texture2DArray" => "texture",
        "texture2DLod" | "texture3DLod" | "textureCubeLod" | "texture2DLodEXT" => "textureLod",
        "texture2DGrad" | "texture2DGradARB" | "texture2DGradEXT" => "textureGrad",
        "texture2DProj" => "textureProj",
        "texture2DProjLod" => "textureProjLod",
        "texelFetch2D" => "texelFetch",
        _ => return None,
    })
}

/// One stage's globals, lifted out of its AST.
#[derive(Default)]
struct Globals {
    /// Vertex inputs (`attribute`, or `in` in the vertex stage).
    attributes: Vec<Decl>,
    /// Varyings: vertex `out` / fragment `in`.
    varyings: Vec<Decl>,
    uniforms: Vec<Decl>,
    samplers: Vec<(String, SamplerKind)>,
    /// Eternal: Iris custom image uniforms (`image3D`, `uimage2D`, ...),
    /// with their GLSL type.
    images: Vec<(String, ImageKind, &'static str)>,
    /// Fragment `out`s, with their explicit location if any.
    outputs: Vec<(Decl, Option<u32>)>,
}

#[derive(Clone)]
struct Decl {
    name: String,
    /// The GLSL type, e.g. `vec4`, without the array part.
    ty: String,
    /// The array part, e.g. `[4]`, or empty.
    array: String,
    flat: bool,
    is_int: bool,
    uniform: Option<UniformType>,
    count: u32,
}

/// `geometry` programs read their albedo texture from [`ALBEDO_SET`];
/// full-screen ones see `texture` and `tex` as plain samplers.
pub fn translate(
    source: ProgramSource,
    vertex_prelude: Prelude,
    fragment_prelude: Prelude,
    geometry: bool,
    alpha_test: AlphaTest,
    images: &[crate::images::ImageDecl],
) -> Result<Translated, TranslateError> {
    let mut vertex = parse(ShaderStage::Vertex, source.vertex)?;
    let mut fragment = parse(ShaderStage::Fragment, source.fragment)?;
    let mut buffers = place_buffer_blocks(&mut vertex);
    buffers.extend(place_buffer_blocks(&mut fragment));
    let mut vertex_globals = lift_globals(ShaderStage::Vertex, &mut vertex)?;
    let mut fragment_globals = lift_globals(ShaderStage::Fragment, &mut fragment)?;
    for varying in builtin_varyings(source) {
        vertex_globals.varyings.push(varying.clone());
        fragment_globals.varyings.push(varying);
    }
    for tu in [&mut vertex, &mut fragment] {
        hoist_global_initializers(tu);
        drop_unreachable(tu);
        define_before_use(tu);
    }

    let (uniforms, uniform_size) = layout_uniforms(&vertex_globals, &fragment_globals);
    let (samplers, albedo) = sampler_bindings(&vertex_globals, &fragment_globals, geometry);
    let mut sampler_names: BTreeMap<String, (String, SamplerKind)> = samplers
        .iter()
        .map(|s| (s.name.clone(), (s.name.clone(), s.kind)))
        .collect();
    if albedo {
        for name in ALBEDO_NAMES {
            sampler_names.insert(
                (*name).to_owned(),
                ("gtexture".to_owned(), SamplerKind::Tex2D),
            );
        }
    }
    let bools: BTreeSet<String> = uniforms
        .iter()
        .filter(|u| u.ty == UniformType::Bool)
        .map(|u| u.name.clone())
        .collect();

    let (image_text, stubbed) = image_decls(
        vertex_globals.images.iter().chain(&fragment_globals.images),
        images,
    );
    let uses_images = vertex_globals.images.len() + fragment_globals.images.len() > stubbed.len();
    let vertex_outputs = rewrite(
        ShaderStage::Vertex,
        &mut vertex,
        &sampler_names,
        &bools,
        &stubbed,
    );
    let fragment_outputs = rewrite(
        ShaderStage::Fragment,
        &mut fragment,
        &sampler_names,
        &bools,
        &stubbed,
    );
    debug_assert!(vertex_outputs.is_empty());

    // Fragment-only varyings go after every slot the vertex ones take.
    let (locations, mut next) = varying_locations(&vertex_globals.varyings);
    let mut shared = shared_decls(&uniforms, uniform_size, &samplers, albedo);
    shared.push_str(&image_text);

    let mut vs = header(vertex_prelude.decls, &shared);
    // The prelude's `main` calls `pomme_attributes` before the pack's.
    let mut fed = String::new();
    for a in &vertex_globals.attributes {
        let value = vertex_prelude
            .attributes
            .iter()
            .find(|(name, _)| *name == a.name)
            .map_or(
                if a.name == "mc_Entity" { "-1.0" } else { "0.0" },
                |(_, value)| value,
            );
        vs.push_str(&format!("{} {}{};\n", a.ty, a.name, a.array));
        if a.array.is_empty() {
            fed.push_str(&format!("    {} = {}({value});\n", a.name, a.ty));
        }
    }
    vs.push_str(&format!("void pomme_attributes() {{\n{fed}}}\n"));
    for v in &vertex_globals.varyings {
        vs.push_str(&interface_decl("out", locations[&v.name], v));
    }
    vs.push_str(&show(&vertex));
    vs.push_str(vertex_prelude.main);

    let mut fs = header(fragment_prelude.decls, &shared);
    for v in &fragment_globals.varyings {
        let location = locations.get(&v.name).copied().unwrap_or_else(|| {
            let l = next;
            next += slots(v);
            l
        });
        fs.push_str(&interface_decl("in", location, v));
    }
    let mut outputs = 0;
    for &index in &fragment_outputs {
        fs.push_str(&format!(
            "layout(location = {index}) out vec4 pomme_FragData{index};\n"
        ));
        outputs = outputs.max(index + 1);
    }
    for (position, (o, location)) in fragment_globals.outputs.iter().enumerate() {
        let location = location.unwrap_or(position as u32);
        fs.push_str(&format!(
            "layout(location = {location}) out {} {}{};\n",
            o.ty, o.name, o.array
        ));
        outputs = outputs.max(location + 1);
    }
    fs.push_str(&show(&fragment));
    // Iris tests only `gl_FragData[0]`, not a declared output.
    let discard = if fragment_outputs.contains(&0) {
        alpha_test.discard("pomme_FragData0.a")
    } else {
        String::new()
    };
    if !discard.is_empty() {
        fs.push_str(alpha_test.declarations());
    }
    fs.push_str(&format!("void pomme_alpha_test() {{\n{discard}}}\n"));
    fs.push_str(fragment_prelude.main);

    Ok(Translated {
        vertex: vs,
        fragment: fs,
        uniforms,
        uniform_size,
        samplers,
        outputs,
        uses_images,
        buffers,
    })
}

/// Eternal: a pack's compute program (`shadowcomp.csh`, ...) as Vulkan
/// GLSL: the same uniforms block, samplers and storage images a graphics
/// program gets, and its own `layout(local_size_*) in;`. The result's
/// `vertex` holds the compute source.
pub fn translate_compute(
    source: &str,
    images: &[crate::images::ImageDecl],
) -> Result<Translated, TranslateError> {
    let mut tu = parse(ShaderStage::Compute, source)?;
    let buffers = place_buffer_blocks(&mut tu);
    let globals = lift_globals(ShaderStage::Compute, &mut tu)?;
    hoist_global_initializers(&mut tu);
    drop_unreachable(&mut tu);
    define_before_use(&mut tu);
    let none = Globals::default();
    let (uniforms, uniform_size) = layout_uniforms(&globals, &none);
    let (samplers, _) = sampler_bindings(&globals, &none, false);
    let sampler_names: BTreeMap<String, (String, SamplerKind)> = samplers
        .iter()
        .map(|s| (s.name.clone(), (s.name.clone(), s.kind)))
        .collect();
    let bools: BTreeSet<String> = uniforms
        .iter()
        .filter(|u| u.ty == UniformType::Bool)
        .map(|u| u.name.clone())
        .collect();
    let (image_text, stubbed) = image_decls(globals.images.iter(), images);
    let uses_images = globals.images.len() > stubbed.len();
    rewrite(
        ShaderStage::Compute,
        &mut tu,
        &sampler_names,
        &bools,
        &stubbed,
    );
    let mut shared = shared_decls(&uniforms, uniform_size, &samplers, false);
    shared.push_str(&image_text);
    shared.push_str(crate::prelude::POLYFILLS);
    let mut cs = header("", &shared);
    cs.push_str(&show(&tu));
    cs.push_str("\nvoid main() {\n    pack_main();\n}\n");
    Ok(Translated {
        vertex: cs,
        fragment: String::new(),
        uniforms,
        uniform_size,
        samplers,
        outputs: 0,
        uses_images,
        buffers,
    })
}

fn parse(stage: ShaderStage, source: &str) -> Result<ast::TranslationUnit, TranslateError> {
    static RESERVED_WORDS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!(r"\b({})\b", RESERVED.join("|"))).expect("static regex")
    });
    let source = RESERVED_WORDS.replace_all(source, "pk_$1");
    ast::TranslationUnit::parse(&source).map_err(|e| TranslateError::Parse {
        stage,
        message: e.to_string(),
    })
}

fn show(tu: &ast::TranslationUnit) -> String {
    let mut out = String::new();
    show_translation_unit(&mut out, tu, FormattingState::default())
        .expect("writing to a String can't fail");
    out
}

fn header(prelude: &str, shared: &str) -> String {
    format!("#version 450\n{prelude}\n{shared}")
}

fn interface_decl(dir: &str, location: u32, v: &Decl) -> String {
    let flat = if v.flat || v.is_int { "flat " } else { "" };
    format!(
        "layout(location = {location}) {flat}{dir} {} {}{};\n",
        v.ty, v.name, v.array
    )
}

/// Locations a varying takes: a matrix column each, times its array length.
fn slots(v: &Decl) -> u32 {
    let per = match v.ty.as_str() {
        "mat2" => 2,
        "mat3" => 3,
        "mat4" => 4,
        _ => 1,
    };
    per * v.count
}

/// The vertex outputs' locations, by name, so the fragment inputs match,
/// and the first location after them.
fn varying_locations(varyings: &[Decl]) -> (BTreeMap<String, u32>, u32) {
    let mut sorted: Vec<&Decl> = varyings.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut next = 0;
    let locations = sorted
        .into_iter()
        .map(|v| {
            let location = next;
            next += slots(v);
            (v.name.clone(), location)
        })
        .collect();
    (locations, next)
}

/// Both stages' loose uniforms, by name, laid out std140.
fn layout_uniforms(vertex: &Globals, fragment: &Globals) -> (Vec<Uniform>, u32) {
    let mut by_name: BTreeMap<&str, &Decl> = BTreeMap::new();
    for d in vertex.uniforms.iter().chain(&fragment.uniforms) {
        by_name.entry(&d.name).or_insert(d);
    }
    let mut offset: u32 = 0;
    let uniforms = by_name
        .values()
        .map(|d| {
            let ty = d.uniform.expect("lifted uniforms have a type");
            let (align, size) = ty.std140();
            let (align, stride) = if d.count > 1 {
                (16, size.next_multiple_of(16))
            } else {
                (align, size)
            };
            offset = offset.next_multiple_of(align);
            let uniform = Uniform {
                name: d.name.clone(),
                ty,
                count: d.count,
                offset,
            };
            offset += stride * d.count;
            uniform
        })
        .collect();
    (uniforms, offset.next_multiple_of(16).max(16))
}

/// Both stages' samplers in [`SAMPLER_SET`], and whether a geometry program
/// uses the albedo texture.
fn sampler_bindings(vertex: &Globals, fragment: &Globals, geometry: bool) -> (Vec<Sampler>, bool) {
    let mut by_name: BTreeMap<&str, SamplerKind> = BTreeMap::new();
    let mut albedo = false;
    for (name, kind) in vertex.samplers.iter().chain(&fragment.samplers) {
        if geometry && ALBEDO_NAMES.contains(&name.as_str()) {
            albedo = true;
        } else {
            by_name.entry(name).or_insert(*kind);
        }
    }
    let samplers = by_name
        .into_iter()
        .enumerate()
        .map(|(i, (name, kind))| Sampler {
            name: name.to_owned(),
            kind,
            binding: 2 * i as u32,
        })
        .collect();
    (samplers, albedo)
}

/// Eternal: both stages' image uniforms: a storage image for each the pack
/// declares (`image.<name>`) in a format a shader takes, a stand-in for the
/// rest. Returns the declarations and the stand-ins' names.
fn image_decls<'a>(
    globals: impl Iterator<Item = &'a (String, ImageKind, &'static str)>,
    declared: &[crate::images::ImageDecl],
) -> (String, BTreeSet<String>) {
    let mut out = String::new();
    let mut seen = BTreeSet::new();
    let mut stubbed: BTreeMap<ImageKind, BTreeSet<String>> = BTreeMap::new();
    for (name, kind, type_name) in globals {
        if !seen.insert(name.clone()) {
            continue;
        }
        let found = declared.iter().enumerate().find(|(_, d)| d.name == *name);
        let format = found.map(|(_, d)| d.internal_format.to_ascii_lowercase());
        match (found, format) {
            (Some((binding, _)), Some(format)) if IMAGE_FORMATS.contains(&format.as_str()) => {
                out.push_str(&format!(
                    "layout(set = {IMAGE_SET}, binding = {binding}, {format}) uniform {type_name} {name};\n"
                ));
            }
            _ => {
                stubbed.entry(*kind).or_default().insert(name.clone());
            }
        }
    }
    let names: BTreeSet<String> = stubbed.values().flatten().cloned().collect();
    for (kind, names) in stubbed {
        out.push_str(&kind.stubs(&names.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    (out, names)
}

/// The uniforms block and sampler bindings, identical in both stages.
fn shared_decls(uniforms: &[Uniform], size: u32, samplers: &[Sampler], albedo: bool) -> String {
    let mut out = String::new();
    if !uniforms.is_empty() {
        out.push_str(&format!(
            "layout(std140, set = {UNIFORM_SET}, binding = 0) uniform PackUniforms {{\n"
        ));
        for u in uniforms {
            let array = if u.count > 1 {
                format!("[{}]", u.count)
            } else {
                String::new()
            };
            let name = if u.ty == UniformType::Bool {
                format!("pomme_bool_{}", u.name)
            } else {
                u.name.clone()
            };
            // std140 places the members at the offsets computed above.
            out.push_str(&format!("    {} {name}{array};\n", u.ty.glsl()));
        }
        out.push_str("};\n");
        debug_assert!(size >= 16);
    }
    if albedo {
        out.push_str(&format!(
            "layout(set = {ALBEDO_SET}, binding = 0) uniform texture2D pt_gtexture;\n\
             layout(set = {ALBEDO_SET}, binding = 1) uniform sampler ps_gtexture;\n"
        ));
    }
    for s in samplers {
        let (texture, sampler, _) = s.kind.glsl();
        out.push_str(&format!(
            "layout(set = {SAMPLER_SET}, binding = {}) uniform {texture} pt_{};\n\
             layout(set = {SAMPLER_SET}, binding = {}) uniform {sampler} ps_{};\n",
            s.binding,
            s.name,
            s.binding + 1,
            s.name
        ));
    }
    out
}

fn storage(spec: &ast::TypeQualifierSpecData) -> Option<&StorageQualifierData> {
    match spec {
        TypeQualifierSpecData::Storage(s) => Some(&s.content),
        _ => None,
    }
}

/// Removes every global interface declaration from `tu` into [`Globals`],
/// along with preprocessor leftovers and precision statements.
fn lift_globals(
    stage: ShaderStage,
    tu: &mut ast::TranslationUnit,
) -> Result<Globals, TranslateError> {
    let mut globals = Globals::default();
    let mut kept = Vec::with_capacity(tu.0.len());
    for decl in std::mem::take(&mut tu.0) {
        match &decl.content {
            ExternalDeclarationData::Preprocessor(_) => continue,
            ExternalDeclarationData::Declaration(d) => match &d.content {
                ast::DeclarationData::Precision(..) => continue,
                ast::DeclarationData::InitDeclaratorList(list)
                    if lift_list(stage, list, &mut globals)? =>
                {
                    continue;
                }
                _ => {}
            },
            ExternalDeclarationData::FunctionDefinition(_) => {}
        }
        kept.push(decl);
    }
    tu.0 = kept;
    Ok(globals)
}

/// Lifts an interface declaration list; `false` leaves it in the program.
fn lift_list(
    stage: ShaderStage,
    list: &ast::InitDeclaratorList,
    globals: &mut Globals,
) -> Result<bool, TranslateError> {
    let head = &list.head;
    let Some(qualifier) = &head.ty.qualifier else {
        return Ok(false);
    };
    let mut flat = false;
    let mut location = None;
    let mut kind = None;
    for spec in &qualifier.qualifiers {
        match &spec.content {
            TypeQualifierSpecData::Interpolation(i) => {
                flat |= i.content == InterpolationQualifierData::Flat;
            }
            TypeQualifierSpecData::Layout(layout) => {
                for id in &layout.ids {
                    if let LayoutQualifierSpecData::Identifier(name, Some(value)) = &id.content
                        && name.as_str() == "location"
                        && let ExprData::IntConst(l) = value.content
                    {
                        location = Some(l as u32);
                    }
                }
            }
            _ => {}
        }
        // Eternal: memory qualifiers (`writeonly`, ...) after `uniform` aren't
        // the storage class.
        if let Some(s) = storage(&spec.content)
            && !matches!(
                s,
                StorageQualifierData::Coherent
                    | StorageQualifierData::Volatile
                    | StorageQualifierData::Restrict
                    | StorageQualifierData::ReadOnly
                    | StorageQualifierData::WriteOnly
            )
        {
            kind = Some(s.clone());
        }
    }
    let Some(kind) = kind else {
        return Ok(false);
    };
    let ty = &head.ty.ty;
    let mut names: Vec<(String, Option<ast::ArraySpecifier>)> = Vec::new();
    if let Some(name) = &head.name {
        names.push((name.as_str().to_owned(), head.array_specifier.clone()));
    }
    for tail in &list.tail {
        names.push((
            tail.ident.ident.as_str().to_owned(),
            tail.ident.array_spec.clone(),
        ));
    }
    let mut type_text = String::new();
    let base = ast::TypeSpecifierData {
        ty: ty.ty.clone(),
        array_specifier: None,
    }
    .into();
    show_type_specifier(&mut type_text, &base, &mut FormattingState::default())
        .expect("writing to a String can't fail");
    let is_int = matches!(
        ty.ty.content,
        TypeSpecifierNonArrayData::Int
            | TypeSpecifierNonArrayData::UInt
            | TypeSpecifierNonArrayData::IVec2
            | TypeSpecifierNonArrayData::IVec3
            | TypeSpecifierNonArrayData::IVec4
            | TypeSpecifierNonArrayData::UVec2
            | TypeSpecifierNonArrayData::UVec3
            | TypeSpecifierNonArrayData::UVec4
    );
    let decl = |name: String, array: Option<ast::ArraySpecifier>| -> Decl {
        let array_spec = array.or_else(|| ty.array_specifier.clone());
        let (array, count) = match &array_spec {
            Some(spec) => {
                let mut text = String::new();
                show_array_spec(&mut text, spec, &mut FormattingState::default())
                    .expect("writing to a String can't fail");
                let count = array_len(spec).unwrap_or(1);
                (text, count)
            }
            None => (String::new(), 1),
        };
        Decl {
            name,
            ty: type_text.clone(),
            array,
            flat,
            is_int,
            uniform: UniformType::of(&ty.ty.content),
            count,
        }
    };
    match (kind, stage) {
        (StorageQualifierData::Attribute, _) | (StorageQualifierData::In, ShaderStage::Vertex) => {
            for (n, a) in names {
                globals.attributes.push(decl(n, a));
            }
        }
        (StorageQualifierData::Varying, _)
        | (StorageQualifierData::Out, ShaderStage::Vertex)
        | (StorageQualifierData::In, ShaderStage::Fragment) => {
            for (n, a) in names {
                globals.varyings.push(decl(n, a));
            }
        }
        (StorageQualifierData::Out, ShaderStage::Fragment) => {
            for (n, a) in names {
                globals.outputs.push((decl(n, a), location));
            }
        }
        (StorageQualifierData::Uniform, _) => {
            if let Some(kind) = ImageKind::of(&ty.ty.content) {
                let type_name = ImageKind::type_name(&ty.ty.content).unwrap_or("image2D");
                for (n, _) in names {
                    globals.images.push((n, kind, type_name));
                }
            } else if let Some(kind) = SamplerKind::of(&ty.ty.content) {
                for (n, _) in names {
                    globals.samplers.push((n, kind));
                }
            } else if UniformType::of(&ty.ty.content).is_some() {
                // The prelude sets `renderStage` and `entityId` per draw.
                for (n, a) in names
                    .into_iter()
                    .filter(|(n, _)| n != "renderStage" && n != "entityId")
                {
                    globals.uniforms.push(decl(n, a));
                }
            } else {
                return Err(TranslateError::Unsupported(format!(
                    "uniform of type {type_text}"
                )));
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Moves non-`const` global initializers into assignments at the start of
/// `main`. Desktop GLSL runs them at startup, and they often read uniforms;
/// naga doesn't take them. An unsized array is sized from its constructor.
fn hoist_global_initializers(tu: &mut ast::TranslationUnit) {
    let mut assignments = Vec::new();
    for decl in &mut tu.0 {
        let ExternalDeclarationData::Declaration(d) = &mut decl.content else {
            continue;
        };
        let ast::DeclarationData::InitDeclaratorList(list) = &mut d.content else {
            continue;
        };
        let is_const = list.head.ty.qualifier.as_ref().is_some_and(|q| {
            q.qualifiers
                .iter()
                .any(|s| storage(&s.content) == Some(&StorageQualifierData::Const))
        });
        if is_const {
            // Eternal: a `const T[] = T[](...)` is sized in place.
            let head = &mut list.head.content;
            if let Some(ast::InitializerData::Simple(init)) =
                head.initializer.as_ref().map(|i| &i.content)
            {
                let init = (**init).clone();
                size_unsized(&mut head.ty.ty.array_specifier, &init);
                size_unsized(&mut head.array_specifier, &init);
            }
            for tail in &mut list.tail {
                if let Some(ast::InitializerData::Simple(init)) =
                    tail.initializer.as_ref().map(|i| &i.content)
                {
                    let init = (**init).clone();
                    size_unsized(&mut tail.ident.array_spec, &init);
                }
            }
            continue;
        }
        let head = &mut list.head.content;
        if let Some(name) = &head.name {
            let name = name.as_str().to_owned();
            if let Some(init) = take_simple_initializer(&mut head.initializer) {
                size_unsized(&mut head.ty.ty.array_specifier, &init);
                size_unsized(&mut head.array_specifier, &init);
                assignments.push((name, init));
            }
        }
        for tail in &mut list.tail {
            let name = tail.ident.ident.as_str().to_owned();
            if let Some(init) = take_simple_initializer(&mut tail.initializer) {
                size_unsized(&mut tail.ident.array_spec, &init);
                assignments.push((name, init));
            }
        }
    }
    if assignments.is_empty() {
        return;
    }
    let statements = assignments.into_iter().map(|(name, init)| {
        let assign = ExprData::Assignment(
            Box::new(variable(&name)),
            ast::AssignmentOpData::Equal.into(),
            Box::new(init),
        );
        ast::StatementData::Expression(ast::ExprStatementData(Some(assign.into())).into()).into()
    });
    for decl in &mut tu.0 {
        if let ExternalDeclarationData::FunctionDefinition(f) = &mut decl.content
            && f.prototype.name.as_str() == "main"
        {
            let body = &mut f.statement.statement_list;
            body.splice(0..0, statements);
            return;
        }
    }
}

/// Moves each function definition below the definitions of the functions it
/// calls, then drops the prototypes that are left with nothing to do. GLSL
/// lets a prototype stand in for a function defined further down; naga's
/// front end mishandles prototypes, and its validator then rejects the
/// program ("Function [89] depends on [104] not processed yet": Ethereal's
/// water, deferred and composite passes). A function only ever moves down,
/// past declarations, so every global it uses is still declared above it;
/// GLSL has no recursion, so the calls form no cycle.
fn define_before_use(tu: &mut ast::TranslationUnit) {
    struct Calls(BTreeSet<String>);
    impl glsl_lang::visitor::Visitor for Calls {
        fn visit_expr(&mut self, expr: &ast::Expr) -> Visit {
            if let ExprData::FunCall(callee, _) = &expr.content {
                match &callee.content {
                    FunIdentifierData::Expr(e) => {
                        if let ExprData::Variable(name) = &e.content {
                            self.0.insert(name.as_str().to_owned());
                        }
                    }
                    FunIdentifierData::TypeSpecifier(t) => {
                        if let ast::TypeSpecifierNonArrayData::TypeName(name) = &t.ty.content {
                            self.0.insert(name.as_str().to_owned());
                        }
                    }
                }
            }
            Visit::Children
        }
    }

    let name_of = |decl: &ast::ExternalDeclaration| match &decl.content {
        ExternalDeclarationData::FunctionDefinition(f) => {
            Some(f.prototype.name.as_str().to_owned())
        }
        _ => None,
    };
    // How many definitions (overloads count apart) each name has left.
    let mut pending_defs: BTreeMap<String, usize> = BTreeMap::new();
    for decl in &tu.0 {
        if let Some(name) = name_of(decl) {
            *pending_defs.entry(name).or_default() += 1;
        }
    }
    let callees = |decl: &ast::ExternalDeclaration, own: &str| -> BTreeSet<String> {
        let mut calls = Calls(BTreeSet::new());
        if let ExternalDeclarationData::FunctionDefinition(f) = &decl.content {
            glsl_lang::visitor::Host::visit(&f.statement, &mut calls);
        }
        calls.0.remove(own);
        calls.0
    };
    // In source order, holding back a definition until all its callees are
    // out; each one placed may release some held back.
    let ready = |calls: &BTreeSet<String>, left: &BTreeMap<String, usize>| {
        calls.iter().all(|c| left.get(c).is_none_or(|&n| n == 0))
    };
    let mut out = Vec::with_capacity(tu.0.len());
    let mut held: Vec<(ast::ExternalDeclaration, String, BTreeSet<String>)> = Vec::new();
    let mut moved = false;
    for decl in std::mem::take(&mut tu.0) {
        let Some(name) = name_of(&decl) else {
            out.push(decl);
            continue;
        };
        let calls = callees(&decl, &name);
        if !ready(&calls, &pending_defs) {
            moved = true;
            held.push((decl, name, calls));
            continue;
        }
        *pending_defs.get_mut(&name).expect("counted") -= 1;
        out.push(decl);
        while let Some(i) = held.iter().position(|(_, _, c)| ready(c, &pending_defs)) {
            let (decl, name, _) = held.remove(i);
            *pending_defs.get_mut(&name).expect("counted") -= 1;
            out.push(decl);
        }
    }
    // With every definition above its callers, a prototype of a defined
    // function says nothing more, and naga mishandles them: a prototype
    // alone, with no call ahead of the definition, still fails validation
    // the same way. A call to a function never defined is the compiler's to
    // report, so those prototypes, and any definition still held, stay.
    if held.is_empty() {
        let defined: BTreeSet<String> = out.iter().filter_map(name_of).collect();
        out.retain(|decl| match &decl.content {
            ExternalDeclarationData::Declaration(d) => match &d.content {
                ast::DeclarationData::FunctionPrototype(p) => !defined.contains(p.name.as_str()),
                _ => true,
            },
            _ => true,
        });
    }
    out.extend(held.into_iter().map(|(decl, ..)| decl));
    if moved {
        tracing::debug!("Shader pack: moved functions below the ones they call");
    }
    tu.0 = out;
}

/// Drops what follows a `discard`, `return`, `break` or `continue` in its
/// block, which never runs. naga's GLSL front end leaves a function call
/// there half-built, and its validator then rejects the program, as with
/// Complementary's sun and moon `discard`ing before their colour maths.
fn drop_unreachable(tu: &mut ast::TranslationUnit) {
    struct Unreachable;
    impl VisitorMut for Unreachable {
        fn visit_compound_statement(&mut self, block: &mut ast::CompoundStatement) -> Visit {
            reachable(&mut block.statement_list);
            Visit::Children
        }

        fn visit_switch_statement(&mut self, switch: &mut ast::SwitchStatement) -> Visit {
            reachable(&mut switch.body);
            Visit::Children
        }
    }
    tu.visit_mut(&mut Unreachable);
}

/// Keeps `statements` up to each jump, and again from the next `case` label.
fn reachable(statements: &mut Vec<ast::Statement>) {
    let mut live = true;
    statements.retain(|s| {
        let keep = live || matches!(s.content, ast::StatementData::CaseLabel(_));
        live = keep && !matches!(s.content, ast::StatementData::Jump(_));
        keep
    });
}

fn take_simple_initializer(initializer: &mut Option<ast::Initializer>) -> Option<ast::Expr> {
    match initializer.take()?.content {
        ast::InitializerData::Simple(expr) => Some(*expr),
        list => {
            *initializer = Some(list.into());
            None
        }
    }
}

/// `[]` sized from an array constructor's argument count.
fn size_unsized(spec: &mut Option<ast::ArraySpecifier>, init: &ast::Expr) {
    let Some(spec) = spec else {
        return;
    };
    let ExprData::FunCall(_, args) = &init.content else {
        return;
    };
    for dim in &mut spec.dimensions {
        if dim.content == ast::ArraySpecifierDimensionData::Unsized {
            *dim = ast::ArraySpecifierDimensionData::ExplicitlySized(Box::new(
                ExprData::IntConst(args.len() as i32).into(),
            ))
            .into();
        }
    }
}

fn array_len(spec: &ast::ArraySpecifier) -> Option<u32> {
    match &spec.dimensions.first()?.content {
        ast::ArraySpecifierDimensionData::ExplicitlySized(e) => match e.content {
            ExprData::IntConst(n) => Some(n as u32),
            ExprData::UIntConst(n) => Some(n),
            _ => None,
        },
        ast::ArraySpecifierDimensionData::Unsized => None,
    }
}

/// The built-in varyings OpenGL passes between the stages that `source`
/// uses: the vertex `gl_FrontColor` the fragment reads as `gl_Color`,
/// `gl_TexCoord[]` and `gl_FogFragCoord`.
fn builtin_varyings(source: ProgramSource) -> Vec<Decl> {
    static TEX_COORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\bgl_TexCoord\s*\[\s*(\d+)\s*\]").expect("static regex")
    });
    let varying = |name: &str, ty: &str, count: u32| Decl {
        name: name.to_owned(),
        ty: ty.to_owned(),
        array: if count > 1 {
            format!("[{count}]")
        } else {
            String::new()
        },
        flat: false,
        is_int: false,
        uniform: None,
        count,
    };
    let mut varyings = Vec::new();
    if source.vertex.contains("gl_FrontColor") || source.fragment.contains("gl_Color") {
        varyings.push(varying("pomme_FrontColor", "vec4", 1));
    }
    let tex_coords = [source.vertex, source.fragment]
        .iter()
        .flat_map(|s| TEX_COORD.captures_iter(s))
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max();
    if let Some(last) = tex_coords {
        // One past the highest index used, and at least two so it stays an
        // array.
        varyings.push(varying("pomme_TexCoord", "vec4", (last + 1).max(2)));
    }
    if source.vertex.contains("gl_FogFragCoord") || source.fragment.contains("gl_FogFragCoord") {
        varyings.push(varying("pomme_FogFragCoord", "float", 1));
    }
    varyings
}

/// Rewrites built-ins, texture calls, sampler and bool-uniform uses and
/// `main`, returning the `gl_FragData` indices written.
fn rewrite(
    stage: ShaderStage,
    tu: &mut ast::TranslationUnit,
    samplers: &BTreeMap<String, (String, SamplerKind)>,
    bools: &BTreeSet<String>,
    stubbed_images: &BTreeSet<String>,
) -> BTreeSet<u32> {
    let mut rewriter = Rewriter {
        stage,
        samplers,
        bools,
        stubbed_images,
        frag_data: BTreeSet::new(),
        sampler_functions: sampler_parameter_positions(tu),
        params: BTreeMap::new(),
        shadowed: BTreeSet::new(),
    };
    tu.visit_mut(&mut rewriter);
    rewriter.frag_data
}

struct Rewriter<'a> {
    stage: ShaderStage,
    /// Each sampler name's binding name and kind.
    samplers: &'a BTreeMap<String, (String, SamplerKind)>,
    bools: &'a BTreeSet<String>,
    /// Eternal: image uniforms with no storage, whose stores are dropped.
    stubbed_images: &'a BTreeSet<String>,
    frag_data: BTreeSet<u32>,
    /// Functions taking samplers, and those parameters' positions.
    sampler_functions: BTreeMap<String, Vec<usize>>,
    /// The current function's sampler parameters.
    params: BTreeMap<String, SamplerKind>,
    /// Names the current function declares, which hide globals of that name.
    shadowed: BTreeSet<String>,
}

fn variable(name: &str) -> ast::Expr {
    ExprData::variable(name).into()
}

fn call(name: &str, args: Vec<ast::Expr>) -> ast::Expr {
    ExprData::FunCall(FunIdentifierData::ident(name).into(), args).into()
}

/// The combined sampler `name` stands for, as its texture and sampler.
fn combined(name: &str, kind: SamplerKind) -> ast::Expr {
    let (_, _, constructor) = kind.glsl();
    call(
        constructor,
        vec![
            variable(&format!("pt_{name}")),
            variable(&format!("ps_{name}")),
        ],
    )
}

fn sampler_param(param: &ast::FunctionParameterDeclaration) -> Option<(String, SamplerKind)> {
    let ast::FunctionParameterDeclarationData::Named(_, declarator) = &param.content else {
        return None;
    };
    Some((
        declarator.ident.ident.as_str().to_owned(),
        sampler_kind(param)?,
    ))
}

fn sampler_kind(param: &ast::FunctionParameterDeclaration) -> Option<SamplerKind> {
    let ty = match &param.content {
        ast::FunctionParameterDeclarationData::Named(_, declarator) => &declarator.ty,
        ast::FunctionParameterDeclarationData::Unnamed(_, ty) => ty,
    };
    SamplerKind::of(&ty.ty.content)
}

/// Functions with sampler parameters, which naga can't take: they get a
/// texture and a sampler for each instead.
fn sampler_parameter_positions(tu: &ast::TranslationUnit) -> BTreeMap<String, Vec<usize>> {
    let mut functions = BTreeMap::new();
    for decl in &tu.0 {
        let prototype = match &decl.content {
            ExternalDeclarationData::FunctionDefinition(f) => &f.prototype,
            ExternalDeclarationData::Declaration(d) => match &d.content {
                ast::DeclarationData::FunctionPrototype(p) => p,
                _ => continue,
            },
            ExternalDeclarationData::Preprocessor(_) => continue,
        };
        let positions: Vec<usize> = prototype
            .parameters
            .iter()
            .enumerate()
            .filter(|(_, p)| sampler_kind(p).is_some())
            .map(|(i, _)| i)
            .collect();
        if !positions.is_empty() {
            functions.insert(prototype.name.as_str().to_owned(), positions);
        }
    }
    functions
}

/// A parameter of the type named `ty` (e.g. `texture2D`).
fn typed_param(ty: &str, name: &str) -> ast::FunctionParameterDeclaration {
    let ty = ast::TypeSpecifierData::from(ast::TypeSpecifierNonArrayData::TypeName(
        ast::TypeNameData::from(ty).into(),
    ));
    named_param(None, ty.into(), name)
}

fn named_param(
    qualifier: Option<ast::TypeQualifier>,
    ty: ast::TypeSpecifier,
    name: &str,
) -> ast::FunctionParameterDeclaration {
    ast::FunctionParameterDeclarationData::Named(
        qualifier,
        ast::FunctionParameterDeclaratorData {
            ty,
            ident: ast::ArrayedIdentifierData {
                ident: ast::IdentifierData::from(name).into(),
                array_spec: None,
            }
            .into(),
        }
        .into(),
    )
    .into()
}

/// Splits `prototype`'s sampler parameters into a texture and a sampler
/// each, returning them by name. Unnamed parameters, which a forward
/// declaration may have and naga can't take, are named by position.
fn split_sampler_params(prototype: &mut ast::FunctionPrototype) -> BTreeMap<String, SamplerKind> {
    let mut split = BTreeMap::new();
    let mut params = Vec::with_capacity(prototype.parameters.len());
    for (i, mut param) in std::mem::take(&mut prototype.parameters)
        .into_iter()
        .enumerate()
    {
        if let ast::FunctionParameterDeclarationData::Unnamed(qualifier, ty) = &param.content {
            param = named_param(qualifier.clone(), ty.clone(), &format!("pomme_param{i}"));
        }
        match sampler_param(&param) {
            Some((name, kind)) => {
                let (texture, sampler, _) = kind.glsl();
                params.push(typed_param(texture, &format!("pt_{name}")));
                params.push(typed_param(sampler, &format!("ps_{name}")));
                split.insert(name, kind);
            }
            None => params.push(param),
        }
    }
    prototype.parameters = params;
    split
}

/// Every name a function declares: its parameters and its locals.
struct Declared(BTreeSet<String>);

impl glsl_lang::visitor::Visitor for Declared {
    fn visit_single_declaration(&mut self, d: &ast::SingleDeclaration) -> Visit {
        if let Some(name) = &d.name {
            self.0.insert(name.as_str().to_owned());
        }
        Visit::Children
    }

    fn visit_single_declaration_no_type(&mut self, d: &ast::SingleDeclarationNoType) -> Visit {
        self.0.insert(d.ident.ident.as_str().to_owned());
        Visit::Children
    }

    fn visit_function_parameter_declarator(
        &mut self,
        d: &ast::FunctionParameterDeclarator,
    ) -> Visit {
        self.0.insert(d.ident.ident.as_str().to_owned());
        Visit::Children
    }
}

impl VisitorMut for Rewriter<'_> {
    fn visit_function_definition(&mut self, f: &mut ast::FunctionDefinition) -> Visit {
        use glsl_lang::visitor::Host;
        let mut declared = Declared(BTreeSet::new());
        f.visit(&mut declared);
        self.shadowed = declared.0;
        let prototype = &mut f.prototype;
        if prototype.name.as_str() == "main" {
            prototype.name = ast::IdentifierData::from("pack_main").into();
        }
        self.params = split_sampler_params(prototype);
        f.statement.visit_mut(self);
        self.shadowed.clear();
        self.params.clear();
        Visit::Parent
    }

    /// A forward declaration, whose sampler parameters split as its
    /// definition's do.
    fn visit_function_prototype(&mut self, prototype: &mut ast::FunctionPrototype) -> Visit {
        split_sampler_params(prototype);
        Visit::Parent
    }

    fn visit_expr(&mut self, expr: &mut ast::Expr) -> Visit {
        if let ExprData::FunCall(callee, args) = &mut expr.content {
            // A call's arguments are rewritten; its name only renamed, so a
            // sampler named like a function (`texture`) stays a call.
            for arg in args.iter_mut() {
                arg.visit_mut(self);
            }
            let name = match &mut callee.content {
                FunIdentifierData::Expr(e) => match &e.content {
                    ExprData::Variable(name) => Some(name.as_str().to_owned()),
                    _ => {
                        e.visit_mut(self);
                        None
                    }
                },
                FunIdentifierData::TypeSpecifier(_) => None,
            };
            let Some(name) = name else {
                return Visit::Parent;
            };
            if let Some(positions) = self.sampler_functions.get(&name) {
                // Each sampler argument is passed as its texture and sampler.
                for &position in positions.iter().rev() {
                    if position < args.len()
                        && let ExprData::FunCall(_, parts) = &mut args[position].content
                        && parts.len() == 2
                    {
                        let parts = std::mem::take(parts);
                        args.splice(position..=position, parts);
                    }
                }
            } else if name == "imageStore"
                && args.first().is_none_or(|a| match &a.content {
                    ExprData::Variable(v) => self.stubbed_images.contains(v.0.as_str()),
                    _ => true,
                })
            {
                // Eternal: a store to an image with no storage (see
                // `ImageKind`) is dropped, its operands with it.
                *expr = ExprData::IntConst(0).into();
            } else if name.starts_with("shadow2D") {
                // `shadow2D` returned a vec4; `texture` on a shadow sampler
                // returns the comparison.
                let lookup = if name.contains("Lod") {
                    "textureLod"
                } else {
                    "texture"
                };
                *expr = call("vec4", vec![call(lookup, std::mem::take(args))]);
            } else if let Some(renamed) = texture_function(&name).or_else(|| builtin(&name)) {
                *callee = FunIdentifierData::ident(renamed).into();
            }
            // Eternal: a vertex stage has no derivatives, so its implicit-LOD
            // `texture(s, uv)` reads level 0 (GLSL's rule); naga rejects the
            // implicit form there ("operations forbidden at this stage"), as
            // in vanilla's `sample_lightmap.glsl`.
            if self.stage == ShaderStage::Vertex
                && let ExprData::FunCall(callee, args) = &mut expr.content
                && let FunIdentifierData::Expr(e) = &callee.content
                && matches!(&e.content, ExprData::Variable(n) if n.as_str() == "texture")
                && args.len() == 2
            {
                *callee = FunIdentifierData::ident("textureLod").into();
                args.push(ExprData::FloatConst(0.0).into());
            }
            return Visit::Parent;
        }
        let replacement = match &expr.content {
            ExprData::Variable(name) => {
                let name = name.as_str();
                if let Some(kind) = self.params.get(name) {
                    Some(combined(name, *kind))
                } else if self.shadowed.contains(name) {
                    None
                } else if let Some((bound, kind)) = self.samplers.get(name) {
                    Some(combined(bound, *kind))
                } else if self.bools.contains(name) {
                    Some(
                        ExprData::Binary(
                            ast::BinaryOpData::NonEqual.into(),
                            Box::new(variable(&format!("pomme_bool_{name}"))),
                            Box::new(ExprData::IntConst(0).into()),
                        )
                        .into(),
                    )
                } else if name == "gl_Color" && self.stage == ShaderStage::Fragment {
                    // The fragment stage's `gl_Color` is the interpolated
                    // `gl_FrontColor`.
                    Some(variable("pomme_FrontColor"))
                } else if name == "gl_VertexID" && self.stage == ShaderStage::Vertex {
                    // Eternal: Vulkan's name for it, as GLSL's signed
                    // `int` (naga types `gl_VertexIndex` unsigned, so
                    // `gl_VertexID - 1` or an `int` assignment wouldn't
                    // type-check).
                    Some(call("int", vec![variable("gl_VertexIndex")]))
                } else if name == "gl_FragColor" {
                    self.frag_data.insert(0);
                    Some(variable("pomme_FragData0"))
                } else {
                    builtin(name).map(variable)
                }
            }
            ExprData::Bracket(array, index) => match (&array.content, &index.content) {
                (ExprData::Variable(name), ExprData::IntConst(i))
                    if name.as_str() == "gl_FragData" =>
                {
                    self.frag_data.insert(*i as u32);
                    Some(variable(&format!("pomme_FragData{i}")))
                }
                _ => None,
            },
            _ => None,
        };
        match replacement {
            Some(replacement) => {
                *expr = replacement;
                Visit::Parent
            }
            None => Visit::Children,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glsl::compile;

    const VS_PRELUDE: Prelude = Prelude {
        decls: "vec4 pomme_Vertex; vec4 pomme_Color; vec4 pomme_MultiTexCoord0; vec3 pomme_Normal;\n\
                mat4 pomme_ModelViewMatrix; mat4 pomme_ProjectionMatrix; mat4 pomme_TextureMatrix[2];\n\
                mat3 pomme_NormalMatrix;\n\
                vec4 pomme_ftransform() { return pomme_ProjectionMatrix * pomme_ModelViewMatrix * pomme_Vertex; }\n",
        main: "void main() { pomme_attributes(); pack_main(); }\n",
        attributes: &[],
    };
    const FS_PRELUDE: Prelude = Prelude {
        decls: "",
        main: "void main() { pack_main(); pomme_alpha_test(); }\n",
        attributes: &[],
    };

    #[test]
    fn custom_images_stub_out_and_unsized_const_arrays_size() {
        let vs = "uniform writeonly uimage3D voxel_img;\n\
                  void main() { imageStore(voxel_img, ivec3(1), uvec4(max(2u - 1, 1), uvec3(0u))); \
                  gl_Position = vec4(float(gl_VertexID % 4)); }";
        let fs = "uniform uimage3D voxel_img; uniform usampler3D voxelSampler;\n\
                  const vec3[] tints = vec3[](vec3(1.0), vec3(0.5));\n\
                  void main() { uint v = imageLoad(voxel_img, ivec3(0)).r + texelFetch(voxelSampler, ivec3(0), 0).r; \
                  gl_FragData[0] = vec4(tints[1] * float(v), 1.0); }";
        let t = translated(vs, fs);
        assert_eq!(t.samplers.len(), 1);
        assert_eq!(t.samplers[0].kind, SamplerKind::UTex3D);
    }

    #[test]
    fn a_function_called_before_its_definition_compiles() {
        // Ethereal's water: a prototype, a caller, then the definition.
        let vs = "void main() { gl_Position = vec4(float(gl_VertexID % 4)); }";
        let fs = "float wave(vec2 p);\n\
                  float shade(vec2 p);\n\
                  vec3 tint(vec2 p) { return vec3(wave(p) * shade(p)); }\n\
                  uniform float frameTimeCounter;\n\
                  float wave(vec2 p) { return sin(p.x + frameTimeCounter); }\n\
                  float shade(vec2 p) { return wave(p.yx) * 0.5; }\n\
                  void main() { gl_FragData[0] = vec4(tint(gl_FragCoord.xy), 1.0); }";
        let t = translated(vs, fs);
        // The last mention of each is its definition.
        let at = |name: &str| t.fragment.rfind(name).unwrap();
        assert!(at("float wave(") < at("vec3 tint("));
        assert!(at("float shade(") < at("vec3 tint("));
        assert!(at("float wave(") < at("float shade("));
    }

    fn translated(vs: &str, fs: &str) -> Translated {
        alpha_tested(vs, fs, AlphaTest::OFF)
    }

    fn alpha_tested(vs: &str, fs: &str, alpha_test: AlphaTest) -> Translated {
        let t = translate(
            ProgramSource {
                vertex: vs,
                fragment: fs,
            },
            VS_PRELUDE,
            FS_PRELUDE,
            true,
            alpha_test,
            &[],
        )
        .unwrap();
        for (stage, src) in [
            (ShaderStage::Vertex, &t.vertex),
            (ShaderStage::Fragment, &t.fragment),
        ] {
            if let Err(e) = compile::compile(stage, src) {
                panic!("{e}\n{src}");
            }
        }
        t
    }

    #[test]
    fn fed_attributes_read_the_preludes_values() {
        let vs = Prelude {
            attributes: &[("mc_Entity", "pomme_mc_Entity")],
            ..VS_PRELUDE
        };
        let t = translate(
            ProgramSource {
                vertex: "#version 120\nattribute vec4 mc_Entity;\nattribute vec4 at_tangent;\n\
                         void main() { gl_Position = ftransform() * mc_Entity.x * at_tangent.x; }\n",
                fragment: "#version 120\nvoid main() { gl_FragColor = vec4(1.0); }\n",
            },
            vs,
            FS_PRELUDE,
            true,
            AlphaTest::OFF,
            &[],
        )
        .unwrap();
        assert!(
            t.vertex.contains("mc_Entity = vec4(pomme_mc_Entity);"),
            "{}",
            t.vertex
        );
        assert!(t.vertex.contains("at_tangent = vec4(0.0);"), "{}", t.vertex);
    }

    #[test]
    fn old_style_program_compiles() {
        let t = translated(
            "#version 120\n\
             varying vec2 texcoord;\nvarying vec4 glcolor;\nattribute vec4 mc_Entity;\n\
             uniform float frameTimeCounter;\n\
             void main() {\n\
               gl_Position = ftransform();\n\
               texcoord = (gl_TextureMatrix[0] * gl_MultiTexCoord0).xy;\n\
               glcolor = gl_Color * (mc_Entity.x < 0.0 ? 1.0 : 0.5) * frameTimeCounter;\n\
             }\n",
            "#version 120\n\
             varying vec2 texcoord;\nvarying vec4 glcolor;\n\
             uniform sampler2D texture;\nuniform float rainStrength;\n\
             void main() {\n\
               vec4 color = texture2D(texture, texcoord) * glcolor;\n\
               color.rgb *= 1 - rainStrength * 0.5;\n\
               gl_FragData[0] = color;\n\
               gl_FragData[2] = vec4(0, 0, 1, 1);\n\
             }\n",
        );
        assert_eq!(t.outputs, 3);
        assert_eq!(
            t.uniforms
                .iter()
                .map(|u| u.name.as_str())
                .collect::<Vec<_>>(),
            ["frameTimeCounter", "rainStrength"]
        );
        // `texture` is the geometry program's albedo, in its own set.
        assert!(
            t.fragment
                .contains("set = 3, binding = 0) uniform texture2D pt_gtexture")
        );
        assert!(t.samplers.is_empty());
    }

    #[test]
    fn new_style_outputs_keep_their_locations() {
        let t = translated(
            "#version 330 compatibility\nout vec2 uv;\nvoid main() { gl_Position = ftransform(); uv = gl_MultiTexCoord0.xy; }\n",
            "#version 330 compatibility\nin vec2 uv;\nuniform sampler2D colortex0;\n\
             /* RENDERTARGETS: 0,3 */\n\
             layout(location = 0) out vec4 albedo;\nlayout(location = 1) out vec4 extra;\n\
             void main() { albedo = texture(colortex0, uv); extra = vec4(uv, 0, 1); }\n",
        );
        assert_eq!(t.outputs, 2);
    }

    #[test]
    fn the_alpha_test_reads_frag_data_zero_only() {
        let vs = "#version 120\nvoid main() { gl_Position = ftransform(); }\n";
        let old = alpha_tested(
            vs,
            "#version 120\nvoid main() { gl_FragData[0] = vec4(1.0); }\n",
            AlphaTest::ONE_TENTH,
        );
        assert!(
            old.fragment
                .contains("if (!(pomme_FragData0.a > 0.1)) discard;")
        );
        let new = alpha_tested(
            vs,
            "#version 330 compatibility\nlayout(location = 0) out vec4 color;\n\
             void main() { color = vec4(1.0); }\n",
            AlphaTest::ONE_TENTH,
        );
        assert!(!new.fragment.contains("discard"));
    }

    #[test]
    fn std140_offsets() {
        let t = translated(
            "#version 120\nvoid main() { gl_Position = ftransform(); }\n",
            "#version 120\nuniform float a;\nuniform vec3 b;\nuniform mat4 c;\nuniform int d;\nuniform bool e;\n\
             void main() { gl_FragColor = vec4(a) + vec4(b, d) + c[0] + (e ? vec4(1) : vec4(0)); }\n",
        );
        let offsets: Vec<_> = t
            .uniforms
            .iter()
            .map(|u| (u.name.as_str(), u.offset))
            .collect();
        assert_eq!(
            offsets,
            [("a", 0), ("b", 16), ("c", 32), ("d", 96), ("e", 100)]
        );
        assert_eq!(t.uniform_size, 112);
    }

    #[test]
    fn shadow_lookups_and_reserved_names() {
        translated(
            "#version 120\nvarying float sample;\nvoid main() { gl_Position = ftransform(); sample = 1.0; }\n",
            "#version 120\nvarying float sample;\nuniform sampler2DShadow shadowtex0;\n\
             void main() { float s = shadow2D(shadowtex0, vec3(0.5, 0.5, sample)).r; gl_FragColor = vec4(s); }\n",
        );
    }

    #[test]
    fn builtin_varyings_pass_between_stages() {
        let t = translated(
            "#version 120
void main() {
               gl_Position = ftransform();
               gl_FrontColor = gl_Color;
               gl_TexCoord[0] = gl_MultiTexCoord0;
               gl_FogFragCoord = length(gl_Position.xyz);
             }
",
            "#version 120
void main() {
               gl_FragColor = gl_Color * gl_TexCoord[0] * gl_FogFragCoord;
             }
",
        );
        assert!(
            t.vertex.contains("out vec4 pomme_FrontColor;"),
            "{}",
            t.vertex
        );
        assert!(
            t.fragment.contains("in vec4 pomme_TexCoord[2];"),
            "{}",
            t.fragment
        );
        assert!(
            t.fragment.contains("in float pomme_FogFragCoord;"),
            "{}",
            t.fragment
        );
    }

    #[test]
    fn code_after_a_jump_is_dropped() {
        let t = translated(
            "#version 120\nvoid main() { gl_Position = ftransform(); }\n",
            "#version 120\nfloat clamped(float x) { return min(x, 1.0); }\n\
             void main() {\n\
                 vec3 c = vec3(0.5);\n\
                 if (c.x > 0.1) { discard; c *= clamped(length(c)); }\n\
                 switch (int(c.y)) { case 0: c.x = 1.0; break; c.x = 2.0; case 1: c.x = 3.0; }\n\
                 gl_FragColor = vec4(c, 1.0);\n\
             }\n",
        );
        assert!(!t.fragment.contains("c.x = 2."), "{}", t.fragment);
        assert!(t.fragment.contains("c.x = 3."), "{}", t.fragment);
    }

    #[test]
    fn forward_declared_sampler_functions() {
        translated(
            "#version 120\nvoid main() { gl_Position = ftransform(); }\n",
            "#version 120\nuniform sampler2D colortex0;\n\
             vec4 sample_at(sampler2D s, vec2 uv);\n\
             vec4 unnamed(sampler2D, vec2);\n\
             void main() { gl_FragColor = unnamed(colortex0, vec2(0.5)); }\n\
             vec4 sample_at(sampler2D s, vec2 uv) { return texture2D(s, uv); }\n\
             vec4 unnamed(sampler2D s, vec2 uv) { return sample_at(s, uv); }\n",
        );
    }

    #[test]
    fn fragment_only_varyings_clear_array_slots() {
        let t = translated(
            "#version 120\nvarying vec4 a[6];\nvoid main() { gl_Position = ftransform(); a[5] = vec4(1); }\n",
            "#version 120\nvarying vec4 a[6];\nvarying float only_here;\n\
             void main() { gl_FragColor = a[5] * only_here; }\n",
        );
        assert!(
            t.fragment
                .contains("layout(location = 6) in float only_here;"),
            "{}",
            t.fragment
        );
    }

    #[test]
    fn integer_varyings_are_flat() {
        let t = translated(
            "#version 330\nout int id;\nvoid main() { gl_Position = ftransform(); id = 3; }\n",
            "#version 330\nin int id;\nout vec4 color;\nvoid main() { color = vec4(id); }\n",
        );
        assert!(t.fragment.contains("flat in int id"), "{}", t.fragment);
    }
}
