#version 450

#include "fog.glsl"

layout(set = 1, binding = 0) uniform texture2D map_tex;
layout(set = 1, binding = 1) uniform sampler map_tex_sampler;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_color;
layout(location = 2) in float v_fog;
layout(location = 3) in vec3 v_fog_color;

layout(location = 0) out vec4 out_color;

// Vanilla `text.fsh`: discarded under 0.1 alpha.
void main() {
    vec4 color = texture(sampler2D(map_tex, map_tex_sampler), v_uv) * v_color;
    if (color.a < 0.1) discard;
    out_color = vec4(apply_fog(color.rgb, v_fog, v_fog_color), color.a);
}
