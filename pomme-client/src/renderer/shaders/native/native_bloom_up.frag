#version 450
// Eternal native shader: one bloom upsample. The coarser level through a
// 3x3 tent, blended into this level's own downsample (`pc.z` towards the
// coarser one), so the chain's weights sum to one: the glow moves light
// around, it doesn't add any. The last pass writes the bloom's strength in
// alpha (`pc.w`), which the tonemap reads; 0 clears the glow.
layout(set = 0, binding = 0) uniform texture2D g_coarse;
layout(set = 0, binding = 1) uniform sampler s_linear;
layout(set = 0, binding = 2) uniform texture2D g_fine;

layout(push_constant) uniform Pc {
    vec4 pc; // xy: coarse texel size, z: weight of the coarser level, w: alpha
};

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

vec3 tap(vec2 o) {
    return textureLod(sampler2D(g_coarse, s_linear), v_uv + o * pc.xy, 0.0).rgb;
}

void main() {
    vec3 t = tap(vec2(0)) * 4.0;
    t += (tap(vec2(-1, 0)) + tap(vec2(1, 0)) + tap(vec2(0, -1)) + tap(vec2(0, 1))) * 2.0;
    t += tap(vec2(-1, -1)) + tap(vec2(1, -1)) + tap(vec2(-1, 1)) + tap(vec2(1, 1));
    t *= 1.0 / 16.0;
    vec3 fine = textureLod(sampler2D(g_fine, s_linear), v_uv, 0.0).rgb;
    out_color = vec4(mix(fine, t, pc.z), pc.w);
}
