// Eternal native shader: reading the sun/moon shadow map. Include after
// native_common.glsl, from a fragment shader. The map is bound here, which
// the including shader can move by defining these first.
//
//   float native_shadow(vec3 rel_pos, vec3 normal)
//
// `rel_pos` is the surface position relative to the eye, as the deferred
// pass reconstructs it; `normal` is its unit world normal. Returns 1 for
// fully lit, 0 for fully shadowed, fading to 1 at the map's edge.
#ifndef NATIVE_SHADOW_SAMPLE_GLSL
#define NATIVE_SHADOW_SAMPLE_GLSL

#ifndef NATIVE_SHADOW_SET
#define NATIVE_SHADOW_SET 1
#endif
#ifndef NATIVE_SHADOW_MAP_BINDING
#define NATIVE_SHADOW_MAP_BINDING 5
#endif
#ifndef NATIVE_SHADOW_SAMPLER_BINDING
#define NATIVE_SHADOW_SAMPLER_BINDING 6
#endif

layout(set = NATIVE_SHADOW_SET, binding = NATIVE_SHADOW_MAP_BINDING) uniform texture2D native_shadow_map;
layout(set = NATIVE_SHADOW_SET, binding = NATIVE_SHADOW_SAMPLER_BINDING) uniform samplerShadow native_shadow_cmp;

float native_shadow_noise(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

float native_shadow(vec3 rel_pos, vec3 normal) {
    if (light_dir.w < 0.5) return 1.0;
    mat4 m = shadow_view_proj;
    // The box's size is in the matrix: x and y span 2 * half blocks, z spans
    // the depth range, both read back from the rows.
    float half_blocks = 1.0 / length(vec3(m[0][0], m[1][0], m[2][0]));
    float depth_per_block = length(vec3(m[0][2], m[1][2], m[2][2]));
    float side = float(textureSize(sampler2D(native_shadow_map, native_shadow_cmp), 0).x);
    float texel = 2.0 * half_blocks / side;

    // Normal offset: slide the receiver off its surface, more where the
    // light grazes it, so a surface doesn't shadow itself.
    float ndl = clamp(dot(normal, light_dir.xyz), -1.0, 1.0);
    float sine = sqrt(max(1.0 - ndl * ndl, 0.0));
    vec3 pos = rel_pos + normal * texel * (1.2 + 2.4 * sine);

    vec4 clip = m * vec4(pos, 1.0);
    vec2 uv = clip.xy * 0.5 + 0.5;
    // Fade out over the outer tenth of the map.
    vec2 edge = min(uv, 1.0 - uv) * 2.0;
    float fade = smoothstep(0.0, 0.1, min(edge.x, edge.y));
    if (fade <= 0.0 || clip.z >= 1.0) return 1.0;

    // A hair of constant bias on top of the offset, in blocks.
    float ref_depth = clip.z - depth_per_block * (0.04 + 0.08 * sine);

    // A rotated Vogel disk of hardware-compared taps; each tap is itself a
    // bilinear 2x2 comparison, so a few taps give a soft edge.
    int taps = clamp(int(shadow.z), 6, 16);
    float angle = native_shadow_noise(gl_FragCoord.xy) * 6.2831853;
    float radius = 1.6 / side;
    float lit = 0.0;
    for (int i = 0; i < taps; i++) {
        float r = sqrt((float(i) + 0.5) / float(taps));
        float a = angle + float(i) * 2.3999632;
        vec2 offset = vec2(cos(a), sin(a)) * r * radius;
        lit += texture(sampler2DShadow(native_shadow_map, native_shadow_cmp),
                       vec3(uv + offset, ref_depth));
    }
    lit /= float(taps);
    return mix(1.0, lit, fade);
}

#endif
