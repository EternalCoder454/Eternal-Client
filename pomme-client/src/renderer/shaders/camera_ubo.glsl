// The frame camera UBO (set 0, binding 0), shared by the fogged passes; a
// single declaration so the std140 layout can't drift between them. Shaders
// that don't fog declare a shorter prefix of the same buffer. Lane meanings
// live on the Rust struct (camera::CameraUniform).
layout(set = 0, binding = 0) uniform CameraUniform {
    mat4 view_proj;
    vec4 camera_pos;
    vec4 fog_color;
    ivec4 camera_block;
    vec4 fog_env;
    // Eternal: Dynamic Lights (`dynamic_lights.rs`). x: count; each light is
    // an anchor-relative position and its block light level in w.
    vec4 dyn_info;
    vec4 dyn_lights[64];
};
