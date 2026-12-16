//! Compiles the terrain's compute shaders (Eternal: split from the client's
//! build script, 2026-12-15) and writes `distant_consts.glsl` for them.

use std::fs;
use std::path::Path;

mod distant_consts {
    include!("src/distant/shader_consts.rs");
}

fn main() {
    let shader_dir = Path::new("shaders");
    let out_dir = std::env::var("OUT_DIR").unwrap();
    println!("cargo:rerun-if-changed=src/distant/shader_consts.rs");
    fs::write(
        Path::new(&out_dir).join("distant_consts.glsl"),
        distant_consts_glsl(),
    )
    .expect("failed to write distant_consts.glsl");

    let compiler = shaderc::Compiler::new().expect("failed to create shaderc compiler");
    let mut options = shaderc::CompileOptions::new().expect("failed to create compile options");
    options.set_target_env(
        shaderc::TargetEnv::Vulkan,
        shaderc::EnvVersion::Vulkan1_0 as u32,
    );
    options.set_source_language(shaderc::SourceLanguage::GLSL);
    let include_dir = shader_dir.to_path_buf();
    let generated_dir = Path::new(&out_dir).to_path_buf();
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

    for file in ["cull.comp", "water_order.comp", "distant_scatter.comp"] {
        let path = shader_dir.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let artifact = compiler
            .compile_into_spirv(
                &source,
                shaderc::ShaderKind::Compute,
                file,
                "main",
                Some(&options),
            )
            .unwrap_or_else(|e| panic!("failed to compile {file}: {e}"));
        fs::write(
            Path::new(&out_dir).join(format!("{file}.spv")),
            artifact.as_binary_u8(),
        )
        .unwrap_or_else(|e| panic!("failed to write {file}.spv: {e}"));
    }
}

/// `distant_consts.glsl`, the same as the client's build script writes: the
/// `uint` constants as `u` literals; plain those that layouts or the
/// preprocessor take.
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
