// Eternal native shader: reads the bloom and light-shaft images in the
// tonemap pass (set 1, bindings 3 and 4, beside the HDR image and sampler).
#ifndef NATIVE_SHAFTS_GLSL
#define NATIVE_SHAFTS_GLSL

layout(set = 1, binding = 3) uniform texture2D g_bloom;   // rgb blur, a strength
layout(set = 1, binding = 4) uniform texture2D g_shafts;  // rgb light, quarter size

// The glow a pixel of the scene gets: the bloom blends the scene towards its
// own blur (so it moves light, not adds it), the shafts add scattered light.
// Sky pixels hold nothing in the HDR image, so the blur is added to them.
vec3 native_glow(vec3 c, vec2 uv, bool sky, bool shafts) {
    vec4 b = textureLod(sampler2D(g_bloom, s_linear), uv, 0.0);
    c = sky ? c + b.rgb * b.a : mix(c, b.rgb, b.a);
    if (shafts) c += textureLod(sampler2D(g_shafts, s_linear), uv, 0.0).rgb;
    return c;
}

#endif
