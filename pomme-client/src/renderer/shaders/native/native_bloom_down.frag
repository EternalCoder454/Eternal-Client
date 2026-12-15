#version 450
// Eternal native shader: one bloom downsample. A 13-tap filter over the
// source (the lit HDR image, then each smaller level), so a one-pixel
// emissive neither flickers nor drops out. `pc.z` caps a tap, which keeps
// a lone glint from lighting the whole chain.
layout(set = 0, binding = 0) uniform texture2D g_src;
layout(set = 0, binding = 1) uniform sampler s_linear;
layout(set = 0, binding = 2) uniform texture2D g_unused;

layout(push_constant) uniform Pc {
    vec4 pc; // xy: source texel size, z: tap cap
};

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

vec3 tap(vec2 uv, vec2 o) {
    return min(textureLod(sampler2D(g_src, s_linear), uv + o * pc.xy, 0.0).rgb, vec3(pc.z));
}

void main() {
    vec2 uv = v_uv;
    vec3 a = tap(uv, vec2(-2, -2)), b = tap(uv, vec2(0, -2)), c = tap(uv, vec2(2, -2));
    vec3 d = tap(uv, vec2(-2, 0)), e = tap(uv, vec2(0, 0)), f = tap(uv, vec2(2, 0));
    vec3 g = tap(uv, vec2(-2, 2)), h = tap(uv, vec2(0, 2)), i = tap(uv, vec2(2, 2));
    vec3 j = tap(uv, vec2(-1, -1)), k = tap(uv, vec2(1, -1));
    vec3 l = tap(uv, vec2(-1, 1)), m = tap(uv, vec2(1, 1));
    vec3 r = (j + k + l + m) * 0.125;
    r += (a + b + d + e) * 0.03125;
    r += (b + c + e + f) * 0.03125;
    r += (d + e + g + h) * 0.03125;
    r += (e + f + h + i) * 0.03125;
    out_color = vec4(r, 1.0);
}
