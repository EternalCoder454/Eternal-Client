#version 450
// Eternal native shader: light shafts. A radial blur of the sky mask (alpha 0
// in the HDR image) towards the sun, or the moon at night, at quarter size.
// What reaches a pixel is the share of the way to the light that is open sky,
// fading with distance from the light and with the air in front of the pixel.
// Warm light at a low sun. Written as rgb, added to the scene by the tonemap.
#include "native/native_common.glsl"

layout(set = 1, binding = 0) uniform texture2D g_hdr;
layout(set = 1, binding = 1) uniform sampler s_near;

layout(push_constant) uniform Pc {
    vec4 pc; // x: shaft strength, y: the light's glow
};

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

const int SAMPLES = 28;

float sky_texel(ivec2 p) {
    return texelFetch(sampler2D(g_hdr, s_near), clamp(p, ivec2(0), ivec2(screen.xy) - 1), 0).a <= 0.0 ? 1.0 : 0.0;
}

// How much of the quarter-size pixel's 4x4 footprint around `uv` is open sky:
// a soft mask, so the march doesn't band where an edge falls between samples.
float sky_at(vec2 uv) {
    ivec2 p = ivec2(clamp(uv, vec2(0.0), vec2(0.9999)) * screen.xy);
    return 0.25 * (sky_texel(p + ivec2(-1, -1)) + sky_texel(p + ivec2(2, -1))
        + sky_texel(p + ivec2(-1, 2)) + sky_texel(p + ivec2(2, 2)));
}

// White noise per pixel: interleaved gradient noise has a diagonal structure
// that the quarter-size upscale turns into visible stripes.
float shaft_noise(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

void main() {
    vec3 l = light_dir.xyz;
    vec4 clip = view_proj * vec4(l * 64.0, 1.0);
    out_color = vec4(0.0);
    if (clip.w <= 0.01 || l.y < -0.02) return;
    vec2 ndc = clip.xy / clip.w;
    // Gone when the light is well off screen or low behind the horizon.
    float seen = (1.0 - smoothstep(1.0, 2.0, max(abs(ndc.x), abs(ndc.y))))
        * smoothstep(-0.02, 0.07, l.y);
    if (seen <= 0.0) return;
    vec2 light_uv = ndc * 0.5 + 0.5;
    vec2 uv = v_uv;
    vec2 to_light = light_uv - uv;
    float aspect = screen.x * screen.w;
    float dist = length(to_light * vec2(aspect, 1.0));
    float falloff = 1.0 - smoothstep(0.0, 1.5, dist);
    falloff *= falloff;
    if (dist > 1.5) return;

    // The light's own glow around its disc (the sky pass draws the disc, so
    // the bloom chain never sees it): bright at its edge, a soft skirt out.
    float day = light_color.w;
    float sun_ness = smoothstep(0.05, 0.5, day);
    // The moon's share follows its phase: a new moon has no glow or shafts.
    float moon = 0.10 * (0.5 + 0.5 * cos(sky_horizon.w * 0.78539816));
    float glow = (1.6 * exp(-dist * 22.0) + 0.30 * exp(-dist * 6.0)) * pc.y
        * mix(moon, 1.0, sun_ness) * (1.0 - 0.7 * time_rain.y);

    float jitter = shaft_noise(gl_FragCoord.xy);
    float open_sky = 0.0;
    for (int i = 0; i < SAMPLES; i++) {
        float t = (float(i) + jitter) / float(SAMPLES);
        open_sky += sky_at(uv + to_light * t);
    }
    open_sky /= float(SAMPLES);

    // Air in front of the pixel: nothing right at the camera, all of it in
    // the sky.
    float depth = texelFetch(sampler2D(g_hdr, s_near), ivec2(clamp(uv, vec2(0.0), vec2(0.9999)) * screen.xy), 0).a;
    float air = depth <= 0.0 ? 0.45 : 0.55 * (1.0 - exp(-depth * 0.02)); // Eternal: less haze veil over lit ground

    float warm = 1.0 - smoothstep(0.05, 0.5, l.y);
    vec3 tint = light_color.rgb / max(max(light_color.r, light_color.g), max(light_color.b, 1e-3));
    tint = mix(vec3(0.55, 0.68, 1.0), tint, sun_ness);
    float strength = pc.x * mix(moon, 1.0, sun_ness) * (1.0 + 0.6 * warm)
        * (1.0 - 0.85 * time_rain.y);
    out_color = vec4(tint * (strength * air * falloff + glow) * open_sky * seen, 0.0);
}
