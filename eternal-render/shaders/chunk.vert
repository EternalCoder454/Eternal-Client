#version 450

#include "fog.glsl"
#include "camera_ubo.glsl"
#include "packing.glsl"
#include "lightmap.glsl"
#include "dyn_light.glsl"
#include "atlas_sprite.glsl"

// Eternal: the section-local terrain vertex, read from its quad's record
// (set 3); ambient occlusion and face shade are multiplied into the tint
// here (the record keeps them apart for shader packs).
#define TERRAIN_QUAD_SET 3
#define TERRAIN_QUAD_BINDING 0
#include "terrain_quad.glsl"
// Binding 1: per-section instance meta for the indirect terrain passes.
layout(location = 5) in ivec3 in_origin;
layout(location = 6) in float in_visibility;

layout(location = 0) out vec2 v_sprite_uv;
layout(location = 1) out vec3 v_color;
layout(location = 3) out float v_visibility;
layout(location = 5) out float v_fog;

void main() {
    fetch_terrain_vertex();
    vec3 local = vec3(in_pos_xy, in_pos_z) * POS_RANGE - POS_BIAS;
    vec3 rel = vec3(in_origin - camera_block.xyz) - camera_pos.xyz + local;
    gl_Position = view_proj * vec4(rel, 1.0);
    // Eternal: atlas UV per vertex, not per fragment.
    v_sprite_uv = atlas_sprite_uv(unpack_sprite_uv(in_uv), in_sprite & ((1u << SPRITE_BITS) - 1u));
    // Eternal: dynamic lights raise the block light.
    vec2 light = vec2(round(in_light_tint.r * 255.0), float(in_uv >> 24));
    if (dyn_info.x > 0.5) light.x = max(light.x, dynamic_block_level(rel) * 16.0);
    v_color = in_light_tint.gba * (in_shade.x * in_shade.y) * sample_lightmap(light).rgb;
    // Vanilla `terrain.vsh`: fully visible within 16 blocks, the section's
    // fade by 32.
    const float FULLY_VISIBLE_RANGE = 16.0;
    v_visibility = mix(
        1.0,
        in_visibility,
        clamp((length(rel) - FULLY_VISIBLE_RANGE) / FULLY_VISIBLE_RANGE, 0.0, 1.0)
    );
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
}
