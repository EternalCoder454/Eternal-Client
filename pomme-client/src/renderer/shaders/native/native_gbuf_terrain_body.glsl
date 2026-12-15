// Shared by the solid and cutout G-buffer fragment shaders; the cutout one
// defines CUTOUT first.
#include "atlas_sprite.glsl"
#include "native/native_common.glsl"

layout(location = 0) in vec2 v_sprite_uv;
layout(location = 1) flat in uint v_sprite;
layout(location = 2) in vec3 v_tint;
layout(location = 3) in vec2 v_light;
layout(location = 4) flat in uint v_face;
layout(location = 5) flat in uint v_entity;
layout(location = 6) in float v_ao;
layout(location = 7) in vec3 v_rel;

layout(location = 0) out vec4 out_albedo;  // sRGB colour, vertex AO
layout(location = 1) out vec4 out_normal;  // oct normal, class, flags
layout(location = 2) out vec4 out_light;   // block, sky

// `Direction` order after 0 = none: down, up, north, south, west, east.
const vec3 FACE_NORMALS[7] = vec3[7](
    vec3(0.0, 1.0, 0.0), vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0),
    vec3(0.0, 0.0, -1.0), vec3(0.0, 0.0, 1.0), vec3(-1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0));

void main() {
    vec4 tex = sample_atlas_sprite(v_sprite_uv, v_sprite);
#ifdef CUTOUT
    if (tex.a < 0.5) discard;
#endif
    uint material = material_of(v_entity);
    uint cls = material & 0xffu;
    uint flags = material >> 8;
    vec3 n = FACE_NORMALS[min(v_face, 6u)];
    // Plants and leaves are lit as if facing the sky, so crossed quads
    // don't flip dark with the side they are seen from.
    if (cls == MAT_PLANT) n = vec3(0.0, 1.0, 0.0);
    // Biome tints (grass, leaves) land olive and muted rather than neon;
    // untinted blocks (concrete, wool, ores) keep their full colour.
    vec3 tint = v_tint;
    float tl = luma(tint);
    tint = mix(vec3(tl), tint, mix(0.78, 0.62, style.x)) * vec3(1.0, 1.0, 0.93) * mix(1.0, 0.97, style.x);
    out_albedo = vec4(tex.rgb * tint, v_ao);
    out_normal = vec4(oct_encode(n), float(cls) / 16.0, float(flags) / 32.0);
    out_light = vec4(v_light, 0.0, 1.0);
}
