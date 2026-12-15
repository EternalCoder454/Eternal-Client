use std::fs;
use std::path::Path;

// Single source of truth for the vertex packing constants, shared with the
// shaders via the generated packing.glsl.
include!("src/renderer/chunk/packing_consts.rs");

// The same for distant terrain's sizes and markers, shared via the generated
// distant_consts.glsl.
mod distant_consts {
    include!("src/renderer/distant/shader_consts.rs");
}

/// `PackedVertex::uv` back to a sprite-local UV, for `packing.glsl`.
const UNPACK_SPRITE_UV: &str = "vec2 unpack_sprite_uv(uint uv) {
    uint mask = (1u << TERRAIN_UV_BITS) - 1u;
    return vec2(uv & mask, (uv >> TERRAIN_UV_BITS) & mask) / TERRAIN_UV_FIXED_SCALE;
}
";

fn main() {
    // `mobile` covers what Android and iOS share: touch, the soft keyboard,
    // no self-update.
    println!("cargo::rustc-check-cfg=cfg(mobile)");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("android" | "ios")
    ) {
        println!("cargo:rustc-cfg=mobile");
    }

    // Where pyronyx's `loaded` feature is on (see Cargo.toml): Vulkan is
    // loaded at runtime rather than linked.
    println!("cargo::rustc-check-cfg=cfg(vulkan_loaded)");
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() != Ok("apple")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android")
    {
        println!("cargo:rustc-cfg=vulkan_loaded");
    }

    // Releases bundle the Vulkan loader (libvulkan.1.dylib) next to the binary,
    // since macOS has no system Vulkan; this rpath lets it be found at runtime.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path");
    }

    // The exe's own icon, for Explorer, the taskbar and shortcuts.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .compile()
            .expect("failed to embed the exe icon");
    }

    let shader_dir = Path::new("src/renderer/shaders");
    let out_dir = std::env::var("OUT_DIR").unwrap();

    compress_block_data(Path::new(&out_dir));
    embed_openal(Path::new(&out_dir));

    println!("cargo:rerun-if-changed=src/renderer/chunk/packing_consts.rs");
    fs::write(
        Path::new(&out_dir).join("packing.glsl"),
        format!(
            "const float POS_RANGE = {POS_RANGE:?};\nconst float POS_BIAS = {POS_BIAS:?};\nconst float TERRAIN_UV_FIXED_SCALE = {TERRAIN_UV_FIXED_SCALE:?};\nconst uint TERRAIN_UV_BITS = {TERRAIN_UV_BITS}u;\nconst uint SPRITE_BITS = {SPRITE_BITS}u;\n{UNPACK_SPRITE_UV}"
        ),
    )
    .expect("failed to write packing.glsl");

    println!("cargo:rerun-if-changed=src/renderer/distant/shader_consts.rs");
    fs::write(
        Path::new(&out_dir).join("distant_consts.glsl"),
        distant_consts_glsl(),
    )
    .expect("failed to write distant_consts.glsl");

    // Eternal: every `.glsl` include in the folder, so a new one (or one
    // left off a hand-kept list, as `dyn_light.glsl` was) still rebuilds the
    // shaders that include it.
    let mut includes: Vec<_> = fs::read_dir(shader_dir)
        .expect("failed to read the shader dir")
        .map(|entry| entry.expect("failed to read a shader dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "glsl"))
        .collect();
    // Eternal: and the native shader's.
    includes.extend(
        fs::read_dir(shader_dir.join("native"))
            .expect("failed to read the native shader dir")
            .map(|entry| entry.expect("native shader dir entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "glsl")),
    );
    includes.sort();
    for include in includes {
        println!("cargo:rerun-if-changed={}", include.display());
    }

    let shaders = [
        ("chunk.vert", shaderc::ShaderKind::Vertex),
        ("chunk.frag", shaderc::ShaderKind::Fragment),
        ("chunk_solid.frag", shaderc::ShaderKind::Fragment),
        ("translucent.frag", shaderc::ShaderKind::Fragment),
        ("distant.vert", shaderc::ShaderKind::Vertex),
        ("distant.frag", shaderc::ShaderKind::Fragment),
        ("distant_bound.vert", shaderc::ShaderKind::Vertex),
        ("distant_bound.frag", shaderc::ShaderKind::Fragment),
        ("distant_setup.frag", shaderc::ShaderKind::Fragment),
        ("distant_blit.frag", shaderc::ShaderKind::Fragment),
        ("distant_cull.vert", shaderc::ShaderKind::Vertex),
        ("distant_cull.frag", shaderc::ShaderKind::Fragment),
        ("distant_scatter.comp", shaderc::ShaderKind::Compute),
        ("distant_prep.comp", shaderc::ShaderKind::Compute),
        ("distant_cmdgen.comp", shaderc::ShaderKind::Compute),
        ("distant_prefix_sum.comp", shaderc::ShaderKind::Compute),
        ("distant_translucents.comp", shaderc::ShaderKind::Compute),
        ("distant_traversal.comp", shaderc::ShaderKind::Compute),
        ("distant_hiz.frag", shaderc::ShaderKind::Fragment),
        ("distant_cleaner_sort.comp", shaderc::ShaderKind::Compute),
        ("distant_cleaner_results.comp", shaderc::ShaderKind::Compute),
        ("distant_visibility_set.comp", shaderc::ShaderKind::Compute),
        ("cube.vert", shaderc::ShaderKind::Vertex),
        ("cube.frag", shaderc::ShaderKind::Fragment),
        ("panorama.vert", shaderc::ShaderKind::Vertex),
        ("panorama.frag", shaderc::ShaderKind::Fragment),
        ("hand.vert", shaderc::ShaderKind::Vertex),
        ("hand.frag", shaderc::ShaderKind::Fragment),
        ("preview.vert", shaderc::ShaderKind::Vertex),
        ("preview.frag", shaderc::ShaderKind::Fragment),
        ("menu_overlay.vert", shaderc::ShaderKind::Vertex),
        ("menu_overlay.frag", shaderc::ShaderKind::Fragment),
        ("block_outline.vert", shaderc::ShaderKind::Vertex),
        ("block_outline.frag", shaderc::ShaderKind::Fragment),
        ("block_overlay.vert", shaderc::ShaderKind::Vertex),
        ("block_overlay.frag", shaderc::ShaderKind::Fragment),
        ("sky.vert", shaderc::ShaderKind::Vertex),
        ("sky.frag", shaderc::ShaderKind::Fragment),
        ("cull.comp", shaderc::ShaderKind::Compute),
        // Eternal: the translucent draws far to near.
        ("water_order.comp", shaderc::ShaderKind::Compute),
        ("blur.vert", shaderc::ShaderKind::Vertex),
        ("entity.vert", shaderc::ShaderKind::Vertex),
        ("custom_geometry.vert", shaderc::ShaderKind::Vertex),
        ("custom_geometry.frag", shaderc::ShaderKind::Fragment),
        ("end_portal.vert", shaderc::ShaderKind::Vertex),
        ("end_portal_screen.vert", shaderc::ShaderKind::Vertex),
        ("end_portal.frag", shaderc::ShaderKind::Fragment),
        ("end_gateway.frag", shaderc::ShaderKind::Fragment),
        ("beacon_beam.vert", shaderc::ShaderKind::Vertex),
        ("beacon_beam.frag", shaderc::ShaderKind::Fragment),
        ("entity.frag", shaderc::ShaderKind::Fragment),
        ("entity_outline.frag", shaderc::ShaderKind::Fragment),
        ("entity_sobel.frag", shaderc::ShaderKind::Fragment),
        (
            "entity_outline_box_blur.frag",
            shaderc::ShaderKind::Fragment,
        ),
        (
            "entity_outline_composite.frag",
            shaderc::ShaderKind::Fragment,
        ),
        ("post_blit.frag", shaderc::ShaderKind::Fragment),
        // Eternal: Render Scale.
        ("world_upscale.frag", shaderc::ShaderKind::Fragment),
        ("lightmap.frag", shaderc::ShaderKind::Fragment),
        ("post_flip.frag", shaderc::ShaderKind::Fragment),
        ("post_invert.frag", shaderc::ShaderKind::Fragment),
        ("post_color_convolve.frag", shaderc::ShaderKind::Fragment),
        ("post_bits.frag", shaderc::ShaderKind::Fragment),
        ("post_box_blur.frag", shaderc::ShaderKind::Fragment),
        ("post_rotscale.vert", shaderc::ShaderKind::Vertex),
        ("post_spiderclip.frag", shaderc::ShaderKind::Fragment),
        ("block_entity.vert", shaderc::ShaderKind::Vertex),
        ("chunk_border.vert", shaderc::ShaderKind::Vertex),
        ("chunk_border.frag", shaderc::ShaderKind::Fragment),
        ("item_entity.vert", shaderc::ShaderKind::Vertex),
        ("item_entity_world.vert", shaderc::ShaderKind::Vertex),
        ("item_entity.frag", shaderc::ShaderKind::Fragment),
        // Eternal: the enchantment glint.
        ("item_glint.frag", shaderc::ShaderKind::Fragment),
        ("item_outline.vert", shaderc::ShaderKind::Vertex),
        ("weather.vert", shaderc::ShaderKind::Vertex),
        ("weather.frag", shaderc::ShaderKind::Fragment),
        ("particle.vert", shaderc::ShaderKind::Vertex),
        ("particle.frag", shaderc::ShaderKind::Fragment),
        ("clouds.vert", shaderc::ShaderKind::Vertex),
        ("clouds.frag", shaderc::ShaderKind::Fragment),
        ("entity_shadow.vert", shaderc::ShaderKind::Vertex),
        ("entity_shadow.frag", shaderc::ShaderKind::Fragment),
        ("world_text.vert", shaderc::ShaderKind::Vertex),
        ("world_text_see_through.vert", shaderc::ShaderKind::Vertex),
        ("world_text.frag", shaderc::ShaderKind::Fragment),
        // Eternal: filled maps.
        ("map.vert", shaderc::ShaderKind::Vertex),
        ("map.frag", shaderc::ShaderKind::Fragment),
        ("world_border.vert", shaderc::ShaderKind::Vertex),
        ("world_border.frag", shaderc::ShaderKind::Fragment),
        // Eternal: the native shader.
        ("native/native_fullscreen.vert", shaderc::ShaderKind::Vertex),
        (
            "native/native_gbuf_terrain.vert",
            shaderc::ShaderKind::Vertex,
        ),
        (
            "native/native_gbuf_terrain.frag",
            shaderc::ShaderKind::Fragment,
        ),
        (
            "native/native_gbuf_terrain_solid.frag",
            shaderc::ShaderKind::Fragment,
        ),
        ("native/native_deferred.frag", shaderc::ShaderKind::Fragment),
        ("native/native_tonemap.frag", shaderc::ShaderKind::Fragment),
        // Eternal: bloom and light shafts.
        (
            "native/native_bloom_down.frag",
            shaderc::ShaderKind::Fragment,
        ),
        ("native/native_bloom_up.frag", shaderc::ShaderKind::Fragment),
        ("native/native_shafts.frag", shaderc::ShaderKind::Fragment),
        ("native/native_water.frag", shaderc::ShaderKind::Fragment),
        // Eternal: distant terrain under the native shader.
        ("native/native_distant.frag", shaderc::ShaderKind::Fragment),
        (
            "native/native_distant_blit.frag",
            shaderc::ShaderKind::Fragment,
        ),
        ("native/native_shadow.vert", shaderc::ShaderKind::Vertex),
        ("native/native_shadow.frag", shaderc::ShaderKind::Fragment),
        (
            "native/native_shadow_solid.frag",
            shaderc::ShaderKind::Fragment,
        ),
    ];

    // Eternal: compiled across threads (at most 8, the memory budget's job
    // count), each with its own compiler; the output is the same.
    for (file, _) in &shaders {
        println!("cargo:rerun-if-changed={}", shader_dir.join(file).display());
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let per_thread = shaders.len().div_ceil(threads);
    std::thread::scope(|scope| {
        for batch in shaders.chunks(per_thread) {
            let out_dir = &out_dir;
            scope.spawn(move || {
                let compiler = shaderc::Compiler::new().expect("failed to create shaderc compiler");
                let options = shader_options(shader_dir, out_dir);
                for (file, kind) in batch {
                    let path = shader_dir.join(file);
                    let source = fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

                    let artifact = compiler
                        .compile_into_spirv(&source, *kind, file, "main", Some(&options))
                        .unwrap_or_else(|e| panic!("failed to compile {file}: {e}"));

                    let out_name = format!("{file}.spv");
                    let out_path = Path::new(out_dir).join(&out_name);
                    fs::create_dir_all(out_path.parent().unwrap()).ok(); // Eternal: native/
                    fs::write(&out_path, artifact.as_binary_u8())
                        .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
                }
            });
        }
    });
}

/// Eternal: one compiler's options; each shader thread makes its own, since
/// shaderc's options aren't shared across threads.
fn shader_options(shader_dir: &Path, out_dir: &str) -> shaderc::CompileOptions<'static> {
    let mut options = shaderc::CompileOptions::new().expect("failed to create compile options");
    options.set_target_env(
        shaderc::TargetEnv::Vulkan,
        shaderc::EnvVersion::Vulkan1_0 as u32,
    );
    options.set_source_language(shaderc::SourceLanguage::GLSL);

    // Includes resolve from the shader dir, falling back to OUT_DIR for
    // generated headers (packing.glsl).
    let include_dir = shader_dir.to_path_buf();
    let generated_dir = Path::new(out_dir).to_path_buf();
    options.set_include_callback(move |requested, _ty, _requesting, _depth| {
        let mut path = include_dir.join(requested);
        if !path.exists() {
            path = generated_dir.join(requested);
        }
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read shader include {requested}: {e}"))?;
        Ok(shaderc::ResolvedInclude {
            resolved_name: path.to_string_lossy().into_owned(),
            content,
        })
    });
    options
}

/// `distant_consts.glsl`: the `uint` constants as `u` literals; plain those
/// that layouts or the preprocessor take.
fn distant_consts_glsl() -> String {
    use distant_consts::*;
    let uints = [
        ("LEVELS", LEVELS),
        ("MAX_NODES", MAX_NODES),
        ("NULL_ID", NULL_ID),
        ("EMPTY_ID", EMPTY_ID),
        ("CLEANER_SENTINEL", CLEANER_SENTINEL),
        ("MAX_REQUESTS", MAX_REQUESTS),
        ("MAX_LISTED", MAX_LISTED),
        ("QUADS_PER_DRAW", QUADS_PER_DRAW),
        ("OPAQUE_DRAWS", OPAQUE_DRAWS),
        ("TRANSLUCENT_DRAWS", TRANSLUCENT_DRAWS),
        ("TEMPORAL_DRAWS", TEMPORAL_DRAWS),
        ("TRANSLUCENT_OFFSET", TRANSLUCENT_OFFSET),
        ("TEMPORAL_OFFSET", TEMPORAL_OFFSET),
        ("NODE_SCATTER_BIT", NODE_SCATTER_BIT),
        ("VISIBILITY_RESET_BIT", VISIBILITY_RESET_BIT),
        ("SEEN_BEFORE_BIT", SEEN_BEFORE_BIT),
    ];
    let plain = [
        ("CLEANER_OUTPUT", u64::from(CLEANER_OUTPUT)),
        ("TRANSLUCENT_BUCKETS", u64::from(TRANSLUCENT_BUCKETS)),
        ("COUNTS_OPAQUE", COUNTS_OPAQUE),
        ("COUNTS_TRANSLUCENT", COUNTS_TRANSLUCENT),
        ("COUNTS_TEMPORAL", COUNTS_TEMPORAL),
        ("COUNTS_CULL_DRAW", COUNTS_CULL_DRAW),
        ("LIST_GROUP", u64::from(LIST_GROUP)),
        ("TRAVERSAL_GROUP_BITS", u64::from(TRAVERSAL_GROUP_BITS)),
        ("CLEANER_SORT_THREADS", u64::from(CLEANER_SORT_THREADS)),
        ("CLEANER_SORT_ELEMS", u64::from(CLEANER_SORT_ELEMS)),
    ];
    let mut glsl = String::from("#ifndef DISTANT_CONSTS_GLSL\n#define DISTANT_CONSTS_GLSL\n");
    for (name, value) in uints {
        glsl += &format!("#define {name} {value}u\n");
    }
    for (name, value) in plain {
        glsl += &format!("#define {name} {value}\n");
    }
    glsl + "#endif\n"
}

/// Deflates every block data table into `OUT_DIR/block-data/`, which
/// `world::block` embeds: the JSON is mostly repeated shape and state data
/// and compresses about twentyfold.
fn compress_block_data(out_dir: &Path) {
    use std::io::Read;

    let data_dir = Path::new("src/world/block/data");
    println!("cargo:rerun-if-changed={}", data_dir.display());
    let out = out_dir.join("block-data");
    fs::create_dir_all(&out).expect("failed to create the block data dir");
    for entry in fs::read_dir(data_dir).expect("failed to read the block data dir") {
        let path = entry.expect("failed to read a block data entry").path();
        let out_path = out.join(path.file_name().expect("block data file name"));
        // Eternal: deflated once; a later build script run keeps an output
        // newer than its JSON instead of deflating it again at level 9.
        let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        if let (Some(src), Some(dst)) = (modified(&path), modified(&out_path))
            && dst >= src
        {
            continue;
        }
        let json =
            fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let mut deflated = Vec::new();
        flate2::read::DeflateEncoder::new(&json[..], flate2::Compression::best())
            .read_to_end(&mut deflated)
            .expect("failed to deflate block data");
        fs::write(&out_path, deflated)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
    }
}

/// Release builds carry OpenAL Soft inside the binary: `POMME_EMBED_OPENAL`
/// names the folder `tools/fetch_openal.py` staged the library alone into.
/// Other builds carry nothing and load the copy `just openal` stages beside
/// them.
fn embed_openal(out_dir: &Path) {
    println!("cargo:rerun-if-env-changed=POMME_EMBED_OPENAL");
    let (bytes, name) = match std::env::var_os("POMME_EMBED_OPENAL") {
        Some(dir) => {
            let mut files = fs::read_dir(&dir)
                .expect("POMME_EMBED_OPENAL isn't a folder")
                .map(|entry| entry.expect("POMME_EMBED_OPENAL unreadable").path());
            let (Some(path), None) = (files.next(), files.next()) else {
                panic!("POMME_EMBED_OPENAL should hold the library alone");
            };
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = fs::read(&path).expect("POMME_EMBED_OPENAL library unreadable");
            let name = path.file_name().and_then(|name| name.to_str());
            (bytes, name.expect("non-UTF-8 library name").to_owned())
        }
        None => (Vec::new(), String::new()),
    };
    fs::write(out_dir.join("openal-embedded"), &bytes).expect("failed to write openal-embedded");
    // FNV-1a, naming the folder each build of the library unpacks into.
    let key = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    println!("cargo:rustc-env=POMME_OPENAL_NAME={name}");
    println!("cargo:rustc-env=POMME_OPENAL_KEY={key:016x}");
}
