#version 450

#include "fog.glsl"

#include "camera_ubo.glsl"

#include "lightmap.glsl"

#include "dyn_light.glsl"

#include "light.glsl"

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 tex_coords;
layout(location = 2) in vec4 normal;

// Per-instance data (binding 1, vertexInputRate = instance): the model
// matrix's top three rows, then tint (half floats), overlay color (unorm8),
// and uv scroll offset (xy), alpha cutoff (z) and light lane (w).
// Eternal: entity transforms are affine, so the bottom row (0, 0, 0, 1) isn't
// sent; `EntityInstance` on the Rust side.
layout(location = 3) in vec4 i_model_row_0;
layout(location = 4) in vec4 i_model_row_1;
layout(location = 5) in vec4 i_model_row_2;
layout(location = 6) in vec4 i_tint;
layout(location = 7) in vec4 i_overlay;
layout(location = 8) in vec4 i_uv;

layout(location = 0) out vec2 v_tex_coords;
layout(location = 1) out vec4 v_tint;
layout(location = 2) out float v_fog;
layout(location = 3) out vec3 v_fog_color;
layout(location = 4) out vec4 v_overlay;
layout(location = 5) out float v_alpha_cutoff;
layout(location = 6) out vec4 v_light;
layout(location = 7) out float v_diffuse;

void main() {
    // The rows laid out as columns: column j is (row0[j], row1[j], row2[j], w).
    mat4 model = mat4(
        vec4(i_model_row_0.x, i_model_row_1.x, i_model_row_2.x, 0.0),
        vec4(i_model_row_0.y, i_model_row_1.y, i_model_row_2.y, 0.0),
        vec4(i_model_row_0.z, i_model_row_1.z, i_model_row_2.z, 0.0),
        vec4(i_model_row_0.w, i_model_row_1.w, i_model_row_2.w, 1.0));
    vec4 world_pos = model * vec4(position, 1.0);
    vec3 rel = world_pos.xyz - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_tex_coords = tex_coords + i_uv.xy;
    v_tint = i_tint;
    v_overlay = i_overlay;
    v_alpha_cutoff = i_uv.z;
    v_light = light_lane_color_dyn(i_uv.w, rel);
    v_diffuse = entity_diffuse(i_uv.w, model, normal.xyz, rel, camera_block.w);
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    v_fog_color = fog_color.rgb;
}
