#version 450

// Eternal: Render Scale. The 3D world, drawn at another size, onto the window:
// bilinear, a 4-tap average when it was drawn larger, and optionally AMD
// FidelityFX Contrast Adaptive Sharpening (MIT licence; see
// THIRD_PARTY_LICENSES.md), written out from the published algorithm.

layout(set = 0, binding = 0) uniform texture2D in_tex;
layout(set = 0, binding = 1) uniform sampler in_tex_sampler;

layout(push_constant) uniform PushConstants {
    // One window texel in the world image's UV space.
    vec2 out_texel;
    // CAS sharpness 0 to 1, or a negative number for none.
    float sharpness;
    // Above 0.5 when the world image is larger than the window.
    float downscale;
};

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

vec3 tap(vec2 uv) {
    return texture(sampler2D(in_tex, in_tex_sampler), uv).rgb;
}

vec3 scene(vec2 uv) {
    if (downscale > 0.5) {
        vec2 o = out_texel * 0.25;
        return 0.25 * (tap(uv + vec2(-o.x, -o.y)) + tap(uv + vec2(o.x, -o.y))
            + tap(uv + vec2(-o.x, o.y)) + tap(uv + vec2(o.x, o.y)));
    }
    return tap(uv);
}

void main() {
    vec3 e = scene(v_uv);
    if (sharpness < 0.0) {
        out_color = vec4(e, 1.0);
        return;
    }
    // Contrast Adaptive Sharpening over the 3x3 window around the pixel.
    vec3 a = scene(v_uv + vec2(-out_texel.x, -out_texel.y));
    vec3 b = scene(v_uv + vec2(0.0, -out_texel.y));
    vec3 c = scene(v_uv + vec2(out_texel.x, -out_texel.y));
    vec3 d = scene(v_uv + vec2(-out_texel.x, 0.0));
    vec3 f = scene(v_uv + vec2(out_texel.x, 0.0));
    vec3 g = scene(v_uv + vec2(-out_texel.x, out_texel.y));
    vec3 h = scene(v_uv + vec2(0.0, out_texel.y));
    vec3 i = scene(v_uv + vec2(out_texel.x, out_texel.y));

    vec3 mn = min(min(min(d, e), min(f, b)), h);
    vec3 mn2 = min(mn, min(min(a, c), min(g, i)));
    mn += mn2;
    vec3 mx = max(max(max(d, e), max(f, b)), h);
    vec3 mx2 = max(mx, max(max(a, c), max(g, i)));
    mx += mx2;

    // Sharpen less where the neighbourhood is already near black or white.
    vec3 amp = clamp(min(mn, 2.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
    amp = sqrt(amp);
    float peak = 8.0 - 3.0 * sharpness;
    vec3 w = -amp / peak;
    vec3 rcp_weight = 1.0 / (1.0 + 4.0 * w);
    out_color = vec4(clamp(((b + d + f + h) * w + e) * rcp_weight, 0.0, 1.0), 1.0);
}
