// Shared by the solid and cutout G-buffer fragment shaders; the cutout one
// defines CUTOUT first.
#include "atlas_sprite.glsl"
#include "native/native_common.glsl"

layout(location = 0) in vec2 v_sprite_uv;
layout(location = 1) in vec3 v_tint_muted; // Eternal: biome tint, muted per vertex
layout(location = 3) in vec2 v_light;
layout(location = 4) flat in uint v_face;
layout(location = 5) flat in uint v_entity;
layout(location = 6) in float v_ao;

layout(location = 0) out vec4 out_albedo;  // sRGB colour, vertex AO
layout(location = 1) out vec4 out_normal;  // oct normal, class
layout(location = 2) out vec4 out_light;   // block, sky

// `Direction` order after 0 = none: down, up, north, south, west, east.
const vec3 FACE_NORMALS[7] = vec3[7](
    vec3(0.0, 1.0, 0.0), vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0),
    vec3(0.0, 0.0, -1.0), vec3(0.0, 0.0, 1.0), vec3(-1.0, 0.0, 0.0),
    vec3(1.0, 0.0, 0.0));

void main() {
    vec4 tex = sample_atlas(v_sprite_uv);
#ifdef CUTOUT
    if (tex.a < 0.5) discard;
#endif
    uint material = material_of(v_entity);
    uint cls = material & 0xffu;
    vec3 n = FACE_NORMALS[min(v_face, 6u)];
    // Plants and leaves are lit as if facing the sky, so crossed quads
    // don't flip dark with the side they are seen from.
    if (cls == MAT_PLANT) n = vec3(0.0, 1.0, 0.0);
    vec3 tint = v_tint_muted;
    if (cls == MAT_SNOW) tex.rgb *= SNOW_ALBEDO; // Eternal
    out_albedo = vec4(tex.rgb * tint, v_ao);
    out_normal = vec4(oct_encode(n), float(cls) / 16.0, 0.0);
    out_light = vec4(v_light, 0.0, 1.0);
}
