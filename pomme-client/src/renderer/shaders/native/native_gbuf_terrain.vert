#version 450

#include "packing.glsl"
#include "native/native_common.glsl"
#include "native/native_wind.glsl"
#include "atlas_sprite.glsl"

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
layout(location = 1) out vec3 v_tint_muted; // Eternal: only the G-buffer reads it
layout(location = 2) out vec3 v_tint;
layout(location = 3) out vec2 v_light;   // block, sky: 0..1
layout(location = 4) flat out uint v_face;
layout(location = 5) flat out uint v_entity;
layout(location = 6) out float v_ao;
layout(location = 7) out vec3 v_rel;

void main() {
    vec3 local = vec3(in_pos_xy, in_pos_z) * POS_RANGE - POS_BIAS;
    // Eternal: waving foliage; the shadow caster applies the same.
    if (style.w > 0.5) {
        local += native_wind(vec3(in_origin) + local, in_entity, unpack_sprite_uv(in_uv), time_rain.x);
    }
    vec3 rel = vec3(in_origin - camera_block.xyz) - camera_pos.xyz + local;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_rel = rel;
    v_sprite_uv = atlas_sprite_uv(unpack_sprite_uv(in_uv), in_sprite & ((1u << SPRITE_BITS) - 1u)); // Eternal: per vertex
    v_face = in_sprite >> SPRITE_BITS;
    v_tint = in_light_tint.gba;
    // Eternal: biome tints (grass, leaves) land olive and muted rather than
    // neon; the mix is linear in the tint, so it is done per vertex.
    float tl = luma(v_tint);
    v_tint_muted = mix(vec3(tl), v_tint, mix(0.78, 0.62, style.x)) * vec3(1.0, 1.0, 0.93) * mix(1.0, 0.97, style.x);
    v_light = vec2(round(in_light_tint.r * 255.0), float(in_uv >> 24)) / 240.0;
    v_ao = in_shade.x;
    v_entity = in_entity;
}
