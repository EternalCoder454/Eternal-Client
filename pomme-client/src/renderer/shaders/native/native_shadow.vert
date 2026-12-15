#version 450
// Eternal native shader: terrain into the sun/moon shadow map. The same
// packed vertices as the G-buffer pass; only the matrix differs.

#include "packing.glsl"
#include "native/native_wind.glsl"
#include "atlas_sprite.glsl"

// A prefix of the camera uniform's layout (view_proj, camera_pos, fog colour
// unused, camera_block), `view_proj` being the light's matrix.
layout(set = 0, binding = 0) uniform ShadowCamera {
    mat4 view_proj;
    vec4 camera_pos;
    vec4 wind;  // x: 1 when foliage waves; camera_pos.w is the seconds
    ivec4 camera_block;
};

layout(location = 0) in vec2 in_pos_xy;
layout(location = 1) in float in_pos_z;
layout(location = 2) in uint in_uv;
layout(location = 3) in uint in_sprite;
layout(location = 4) in vec4 in_light_tint;
layout(location = 5) in ivec3 in_origin;
layout(location = 6) in float in_visibility;
layout(location = 7) in vec4 in_shade;
layout(location = 8) in uint in_entity;

layout(location = 0) out vec2 v_sprite_uv;

void main() {
    vec3 local = vec3(in_pos_xy, in_pos_z) * POS_RANGE - POS_BIAS;
    if (wind.x > 0.5) {
        local += native_wind(vec3(in_origin) + local, in_entity, unpack_sprite_uv(in_uv), camera_pos.w);
    }
    vec3 rel = vec3(in_origin - camera_block.xyz) - camera_pos.xyz + local;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_sprite_uv = atlas_sprite_uv(unpack_sprite_uv(in_uv), in_sprite & ((1u << SPRITE_BITS) - 1u)); // Eternal: per vertex
}
