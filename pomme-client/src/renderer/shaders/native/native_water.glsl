// Eternal native shader: water, glass and ice helpers. Include from
// native_water.frag after native_common.glsl, the shadow sampler and
// native_atmosphere.glsl. Set 2 (the water pass's own): the lit scene
// (alpha is each pixel's distance, 0 for sky), a sampler, SkyParams, the
// shadow map and the WaterParams buffer.
#ifndef NATIVE_WATER_GLSL
#define NATIVE_WATER_GLSL

layout(set = 2, binding = 0) uniform texture2D w_scene;
layout(set = 2, binding = 1) uniform sampler w_linear;
layout(set = 2, binding = 5) uniform WaterParams {
    vec4 water;  // x 1 for the stronger waves, y 1 for screen-space reflections, z steps
};

// Wave height at a world xz, in blocks of nothing in particular: a few
// scrolling noise octaves; `rich` adds the finer ones.
float wave_height(vec2 p, float t, bool rich) {
    float h = vnoise2(p * 0.33 + vec2(t * 0.17, t * 0.11));
    h += 0.55 * vnoise2(p * 0.80 + vec2(-t * 0.29, t * 0.21));
    if (rich) {
        h += 0.30 * vnoise2(p * 1.9 + vec2(t * 0.52, -t * 0.37));
        h += 0.08 * vnoise2(p * 4.3 + vec2(-t * 0.80, -t * 0.66));
    }
    return h;
}

// The surface normal of an up-facing water face at world xz.
vec3 wave_normal(vec2 p, float dist) {
    bool rich = water.x > 0.5;
    float t = time_rain.x;
    float strength = (rich ? 0.30 : 0.14) * (1.0 + 1.5 * time_rain.y);
    strength *= 1.0 - smoothstep(40.0, 110.0, dist);
    const float e = 0.07;
    float h0 = wave_height(p, t, rich);
    float hx = wave_height(p + vec2(e, 0.0), t, rich);
    float hz = wave_height(p + vec2(0.0, e), t, rich);
    vec2 g = vec2(hx - h0, hz - h0) / e * strength;
    return normalize(vec3(-g.x, 1.0, -g.y));
}

// Fresnel reflectance (Schlick) for a surface with normal incidence `f0`.
float fresnel(float cos_theta, float f0) {
    return f0 + (1.0 - f0) * pow(1.0 - clamp(cos_theta, 0.0, 1.0), 5.0);
}

// What the sky shows in `dir`, for reflections: no clouds, no sun disc (the
// glint is added separately, shadowed), a little night.
vec3 water_sky(vec3 dir) {
    dir.y = max(dir.y, 0.02);
    dir = normalize(dir);
    return native_sky_base(dir) + native_celestial_glow(dir) * 0.5;
}

// The scene at a pixel: rgb and distance (0 for sky).
vec4 scene_at(ivec2 p) {
    return texelFetch(sampler2D(w_scene, w_linear), clamp(p, ivec2(0), ivec2(screen.xy) - 1), 0);
}

// Screen-space reflection: marches `dir` from `origin` (both eye-relative)
// against the lit scene's distances. Returns the hit colour with its
// confidence in w (0 for a miss), fading at the screen's edges.
vec4 water_ssr(vec3 origin, vec3 dir, float jitter) {
    int steps = int(water.z);
    float step_len = 0.9 + length(origin) * 0.02;
    vec3 prev = origin;
    float t = step_len * jitter;
    for (int i = 0; i < steps; i++) {
        t += step_len;
        step_len *= 1.35;
        vec3 pos = origin + dir * t;
        vec4 clip = view_proj * vec4(pos, 1.0);
        if (clip.w <= 0.05) break;
        vec2 uv = clip.xy / clip.w * 0.5 + 0.5;
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) break;
        vec4 s = scene_at(ivec2(uv * screen.xy));
        float ray_d = length(pos);
        if (s.a > 0.0 && ray_d > s.a && ray_d - s.a < step_len * 0.6 + 0.4) {
            // Refine inside the last interval.
            vec3 lo = prev;
            vec3 hi = pos;
            for (int k = 0; k < 5; k++) {
                vec3 mid = 0.5 * (lo + hi);
                vec4 mc = view_proj * vec4(mid, 1.0);
                vec2 muv = mc.xy / mc.w * 0.5 + 0.5;
                vec4 ms = scene_at(ivec2(clamp(muv, 0.0, 1.0) * screen.xy));
                if (ms.a > 0.0 && length(mid) > ms.a) hi = mid; else lo = mid;
            }
            vec4 hc = view_proj * vec4(hi, 1.0);
            vec2 huv = clamp(hc.xy / hc.w * 0.5 + 0.5, 0.0, 1.0);
            vec4 hit = scene_at(ivec2(huv * screen.xy));
            if (hit.a <= 0.0) return vec4(0.0);
            vec2 edge = min(huv, 1.0 - huv);
            float fade = smoothstep(0.0, 0.12, min(edge.x, edge.y));
            fade *= 1.0 - smoothstep(0.6, 1.0, float(i) / float(steps));
            return vec4(hit.rgb, fade);
        }
        prev = pos;
    }
    return vec4(0.0);
}

#endif
