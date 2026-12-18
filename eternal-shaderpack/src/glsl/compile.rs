//! Translated pack GLSL to SPIR-V through naga, in pure Rust; glslang for
//! the programs naga's GLSL front end can't take (atomics, image
//! compare-exchange, image atomics whose result is read).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderStage {
    Vertex,
    Fragment,
    /// Eternal: a pack's compute program (`*.csh`).
    Compute,
}

#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    #[error("{stage:?} shader: {message}")]
    Parse { stage: ShaderStage, message: String },
    #[error("{stage:?} shader doesn't validate: {message}")]
    Validate { stage: ShaderStage, message: String },
    #[error("{stage:?} shader: SPIR-V output failed: {message}")]
    Output { stage: ShaderStage, message: String },
}

/// Compiles Vulkan GLSL 450 to SPIR-V words: naga first, then glslang when
/// naga rejects the program. naga's error is the one returned when both do.
pub fn compile(stage: ShaderStage, source: &str) -> Result<Vec<u32>, CompileError> {
    match compile_naga(stage, source) {
        Ok(words) => Ok(words),
        Err(naga_error @ (CompileError::Parse { .. } | CompileError::Validate { .. })) => {
            match compile_glslang(stage, source) {
                Ok(words) => {
                    tracing::debug!(
                        "Shader pack {stage:?} program compiled by glslang; naga: {naga_error}"
                    );
                    Ok(words)
                }
                Err(glslang) => {
                    tracing::debug!("glslang also failed: {glslang}");
                    Err(naga_error)
                }
            }
        }
        Err(other) => Err(other),
    }
}

/// The macro the polyfills that only naga needs are hidden behind.
pub const GLSLANG_MACRO: &str = "POMME_GLSLANG";

/// Eternal: set when the device has only Vulkan 1.1, which can't load
/// SPIR-V 1.5; packs then compile for 1.1 (SPIR-V 1.3).
static VULKAN_1_1_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: the device's Vulkan version, set once it's chosen.
pub fn set_device_vulkan_1_2(has_1_2: bool) {
    if !has_1_2 {
        tracing::info!("Vulkan 1.1 device: shader packs compile for SPIR-V 1.3");
    }
    VULKAN_1_1_ONLY.store(!has_1_2, std::sync::atomic::Ordering::Relaxed);
}

/// Compiles with glslang (Vulkan 1.2, SPIR-V 1.5; 1.1 and 1.3 on an older
/// device). Packs draw in OpenGL's orientation, which glslang leaves as
/// written, as naga is told to.
pub fn compile_glslang(stage: ShaderStage, source: &str) -> Result<Vec<u32>, String> {
    use glslang::{
        Compiler, CompilerOptions, ShaderInput, ShaderSource, SpirvVersion, Target, VulkanVersion,
    };
    let compiler = Compiler::acquire().ok_or("glslang didn't start")?;
    let glslang_stage = match stage {
        ShaderStage::Vertex => glslang::ShaderStage::Vertex,
        ShaderStage::Fragment => glslang::ShaderStage::Fragment,
        ShaderStage::Compute => glslang::ShaderStage::Compute,
    };
    let options = CompilerOptions {
        target: if VULKAN_1_1_ONLY.load(std::sync::atomic::Ordering::Relaxed) {
            Target::Vulkan {
                version: VulkanVersion::Vulkan1_1,
                spirv_version: SpirvVersion::SPIRV1_3,
            }
        } else {
            Target::Vulkan {
                version: VulkanVersion::Vulkan1_2,
                spirv_version: SpirvVersion::SPIRV1_5,
            }
        },
        ..CompilerOptions::default()
    };
    let text = ShaderSource::from(source);
    let defines: [(&str, Option<&str>); 1] = [(GLSLANG_MACRO, None)];
    let input = ShaderInput::new(&text, glslang_stage, &options, Some(&defines[..]), None)
        .map_err(|e| e.to_string())?;
    let shader = compiler.create_shader(input).map_err(|e| e.to_string())?;
    shader.compile().map_err(|e| e.to_string())
}

fn compile_naga(stage: ShaderStage, source: &str) -> Result<Vec<u32>, CompileError> {
    let naga_stage = match stage {
        ShaderStage::Vertex => naga::ShaderStage::Vertex,
        ShaderStage::Fragment => naga::ShaderStage::Fragment,
        ShaderStage::Compute => naga::ShaderStage::Compute,
    };
    let module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(naga_stage), source)
        .map_err(|e| CompileError::Parse {
            stage,
            message: e.emit_to_string(source),
        })?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| CompileError::Validate {
        stage,
        message: e.emit_to_string(source),
    })?;
    // Packs draw in OpenGL's orientation; naga's default flips `gl_Position.y`
    // into Vulkan's, which would turn every pass, full-screen ones too.
    let mut options = naga::back::spv::Options::default();
    options
        .flags
        .remove(naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE);
    naga::back::spv::write_vec(&module, &info, &options, None).map_err(|e| CompileError::Output {
        stage,
        message: e.to_string(),
    })
}
