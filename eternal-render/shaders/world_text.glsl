// Vanilla `text.vsh`; `IS_SEE_THROUGH` skips the lightmap and fog.

#include "fog.glsl"
#include "camera_ubo.glsl"

#include "lightmap.glsl"

// Eternal: one quad an instance (`WorldTextQuad`), its corner picked by the
// index buffer's 0..3: the top-left `corner`, then `corner + across`,
// `corner + across + down` and `corner + down`, added in the order the CPU
// added them when it wrote four vertices. An `EXPLICIT_BIT` quad (an
// untextured backdrop) carries its corners 0, 1 and 3 in `corner`, `across`
// and `down` and corner 2 in `uv_rect.xyz`.
layout(location = 0) in vec3 corner;
layout(location = 1) in vec3 across;
layout(location = 2) in vec3 down;
// `u0, v0, u1, v1`.
layout(location = 3) in vec4 uv_rect;
layout(location = 4) in vec2 color_rg;
layout(location = 5) in vec2 color_ba;
// Layer in bits 0..16, texture select in 16..18 (0, 1, or 2 for none), light
// in 18..26 as sky << 4 | block, bit 26 unlit, bit 27 shared tag text, bit 28
// explicit corners; see `WorldTextQuad`.
layout(location = 6) in uint flags;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_layer;
layout(location = 2) out float v_tex;
layout(location = 3) out vec4 v_color;
layout(location = 4) out float v_fog;
layout(location = 5) out vec3 v_fog_color;

void main() {
    int quad_corner = gl_VertexIndex & 3;
    // `precise`: the same additions as the CPU's, unreordered, so the
    // positions match its bit for bit.
    precise vec3 position;
    vec2 uv;
    if ((flags & (1u << 28)) != 0u) {
        if (quad_corner == 0) {
            position = corner;
        } else if (quad_corner == 1) {
            position = across;
        } else if (quad_corner == 2) {
            position = uv_rect.xyz;
        } else {
            position = down;
        }
        uv = vec2(0.0);
    } else {
        if (quad_corner == 0) {
            position = corner;
        } else if (quad_corner == 1) {
            position = corner + across;
        } else if (quad_corner == 2) {
            position = (corner + across) + down;
        } else {
            position = corner + down;
        }
        uv = vec2(quad_corner == 1 || quad_corner == 2 ? uv_rect.z : uv_rect.x,
            quad_corner >= 2 ? uv_rect.w : uv_rect.y);
    }
    vec4 color = vec4(color_rg, color_ba);
    float layer = float(flags & 0xFFFFu);
    uint tex_code = (flags >> 16) & 3u;
    float tex_select = tex_code == 2u ? -1.0 : float(tex_code);
    uint light_bits = (flags >> 18) & 0xFFu;
    float light = (flags & (1u << 26)) != 0u
        ? -1.0
        : float(light_bits & 15u) * 16.0 + float(light_bits >> 4) * 4096.0;
    vec3 rel = position - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_uv = uv;
    v_layer = layer;
    v_tex = tex_select;
    v_fog_color = fog_color.rgb;
#ifdef IS_SEE_THROUGH
    // Eternal: a name tag's text shared with the depth-tested pass, which
    // draws it at full alpha (`SHARED_TAG_BIT`).
    if ((flags & (1u << 27)) != 0u) {
        color.a *= 0.5;
    }
    v_color = color;
    v_fog = 0.0;
#else
    v_color = color * light_lane_color(light);
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
#endif
}
