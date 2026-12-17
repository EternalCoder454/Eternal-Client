// Vanilla `text.vsh`; `IS_SEE_THROUGH` skips the lightmap and fog.

#include "fog.glsl"
#include "camera_ubo.glsl"

#include "lightmap.glsl"

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec2 color_rg;
layout(location = 3) in vec2 color_ba;
// Layer in bits 0..16, texture select in 16..18 (0, 1, or 2 for none), light
// in 18..26 as sky << 4 | block, bit 26 unlit; see `WorldTextVertex`.
layout(location = 4) in uint flags;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_layer;
layout(location = 2) out float v_tex;
layout(location = 3) out vec4 v_color;
layout(location = 4) out float v_fog;
layout(location = 5) out vec3 v_fog_color;

void main() {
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
