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

// Eternal: the Vogel disk's unit directions (angle i * golden angle) and
// sqrt(i + 0.5), so a tap costs a 2x2 rotation, not sqrt, cos and sin.
const vec2 VOGEL_DIR[16] = vec2[16](
    vec2(1.0000000, 0.0000000), vec2(-0.7373689, 0.6754903),
    vec2(0.0874257, -0.9961710), vec2(0.6084389, 0.7936007),
    vec2(-0.9847135, -0.1741818), vec2(0.8437552, -0.5367282),
    vec2(-0.2596041, 0.9657151), vec2(-0.4609072, -0.8874483),
    vec2(0.9393214, 0.3430384), vec2(-0.9243455, 0.3815567),
    vec2(0.4238457, -0.9057344), vec2(0.2992842, 0.9541640),
    vec2(-0.8652114, -0.5014073), vec2(0.9766757, -0.2147198),
    vec2(-0.5751291, 0.8180627), vec2(-0.1285111, -0.9917081));
const float VOGEL_R[16] = float[16](
    0.7071068, 1.2247449, 1.5811388, 1.8708287, 2.1213203, 2.3452079,
    2.5495098, 2.7386128, 2.9154759, 3.0822070, 3.2403703, 3.3911650,
    3.5355339, 3.6742346, 3.8078866, 3.9370039);

float native_shadow(vec3 rel_pos, vec3 normal) {
    if (light_dir.w < 0.5) return 1.0;
    mat4 m = shadow_view_proj;
    // The depth range is in the matrix, read back from its z row.
    float depth_per_block = length(vec3(m[0][2], m[1][2], m[2][2]));
    // Eternal: the map's side and texel come from the frame uniform.
    float side = shadow.y;
    float texel = shadow.x;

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
    float radius = 1.6 / side * inversesqrt(float(taps));
    vec2 rot = vec2(cos(angle), sin(angle));
    float lit = 0.0;
    for (int i = 0; i < taps; i++) {
        vec2 d = VOGEL_DIR[i];
        vec2 offset = vec2(d.x * rot.x - d.y * rot.y, d.x * rot.y + d.y * rot.x) * (VOGEL_R[i] * radius);
        lit += texture(sampler2DShadow(native_shadow_map, native_shadow_cmp),
                       vec3(uv + offset, ref_depth));
    }
    lit /= float(taps);
    return mix(1.0, lit, fade);
}

#endif
