#version 450

#include "native/native_common.glsl"
#include "native/native_shadow_sample.glsl"

layout(set = 1, binding = 0) uniform texture2D g_albedo;
layout(set = 1, binding = 1) uniform texture2D g_normal;
layout(set = 1, binding = 2) uniform texture2D g_light;
layout(set = 1, binding = 3) uniform texture2D g_depth;
layout(set = 1, binding = 4) uniform sampler s_nearest;

layout(location = 0) out vec4 out_hdr;  // linear HDR; w is the distance, 0 for sky

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    float depth = texelFetch(sampler2D(g_depth, s_nearest), p, 0).r;
    if (depth >= 1.0) {
        out_hdr = vec4(0.0);
        return;
    }
    vec4 a = texelFetch(sampler2D(g_albedo, s_nearest), p, 0);
    vec4 nm = texelFetch(sampler2D(g_normal, s_nearest), p, 0);
    vec2 light = texelFetch(sampler2D(g_light, s_nearest), p, 0).rg;
    vec2 ndc = gl_FragCoord.xy * screen.zw * 2.0 - 1.0;
    vec4 h = inv_view_proj * vec4(ndc, depth, 1.0);
    vec3 rel = h.xyz / h.w;
    vec3 n = oct_decode(nm.rg);
    uint cls = uint(round(nm.b * 16.0));
    vec3 albedo = pow(a.rgb, vec3(2.2));
    vec3 hdr = native_light(albedo, n, light, a.a, rel, cls, native_shadow(rel, n));
    out_hdr = vec4(hdr, max(length(rel), 0.001));
}
