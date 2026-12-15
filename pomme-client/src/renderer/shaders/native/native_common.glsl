// Eternal native shader: what every pass shares. Include after
// camera_ubo.glsl (set 0 binding 0). The frame uniform mirrors
// `native_shader/uniforms.rs` field for field (std140); the material
// numbers mirror `native_shader/materials.rs`.
#ifndef NATIVE_COMMON_GLSL
#define NATIVE_COMMON_GLSL

#include "camera_ubo.glsl"

layout(set = 0, binding = 1) uniform NativeFrame {
    mat4 inv_view_proj;
    mat4 shadow_view_proj;
    vec4 sun_dir;      // xyz towards the sun, w its height
    vec4 moon_dir;     // xyz towards the moon, w its height
    vec4 light_dir;    // xyz towards the shadow-casting light, w 1 if shadows
    vec4 light_color;  // rgb light colour x strength, w daylight
    vec4 sky_zenith;   // rgb linear, w 1 for Vivid
    vec4 sky_horizon;  // rgb linear
    vec4 ambient;      // rgb sky ambient, w floor
    vec4 block_tint;   // rgb block light colour
    vec4 time_rain;    // x seconds, y rain, z thunder, w wetness
    vec4 world;        // x dimension, y cold biome, z submerged, w frame
    vec4 style;        // x style, y exposure, z saturation, w 1 if foliage waves
    vec4 screen;       // xy px, zw reciprocal
    vec4 shadow;       // x texel in blocks, y side in texels, z taps, w distance
};

// Material classes (`materials.rs`).
const uint MAT_MATTE = 0u;
const uint MAT_LEAVES = 1u;
const uint MAT_PLANT = 2u;
const uint MAT_WATER = 3u;
const uint MAT_ICE = 4u;
const uint MAT_SNOW = 5u;

// Eternal: snow's albedo (sRGB) is pulled down so sunlit snow keeps its grain
// instead of clipping to flat white (user: "too bright, hurts my eyes").
const float SNOW_ALBEDO = 0.74;
// The same for distant terrain, which has no materials: near-white, colourless
// texels (snow seen far away) get the snow factor.
vec3 soften_far_white(vec3 srgb) {
    float l = dot(srgb, vec3(0.2126, 0.7152, 0.0722));
    float sat = max(max(srgb.r, srgb.g), srgb.b) - min(min(srgb.r, srgb.g), srgb.b);
    float w = smoothstep(0.78, 0.9, l) * (1.0 - smoothstep(0.06, 0.14, sat));
    return srgb * mix(1.0, SNOW_ALBEDO, w);
}
const uint MAT_METAL = 6u;
const uint MAT_GLASS = 7u;
const uint MAT_ORE = 8u;
const uint MAT_EMIT_WARM = 9u;
const uint MAT_EMIT_CYAN = 10u;
const uint MAT_EMIT_PURPLE = 11u;
const uint MAT_EMIT_RED = 12u;
const uint FLAG_FULL_BRIGHT = 1u;  // flag bits after the >> 8

// The material a vertex's packed `entity` names: the mesher stores
// ((material + 1) << 1) | fluid, and 0 for a block the table doesn't name.
uint material_of(uint entity) {
    uint id = entity >> 1u;
    return id == 0u ? 0u : id - 1u;
}

// Octahedral normal encoding.
vec2 oct_encode(vec3 n) {
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    vec2 e = n.xy;
    if (n.z < 0.0) e = (1.0 - abs(n.yx)) * vec2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return e * 0.5 + 0.5;
}

vec3 oct_decode(vec2 f) {
    f = f * 2.0 - 1.0;
    vec3 n = vec3(f, 1.0 - abs(f.x) - abs(f.y));
    float t = clamp(-n.z, 0.0, 1.0);
    n.xy += vec2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}

float luma(vec3 c) {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

// Interleaved gradient noise, a cheap per-pixel dither.
float ign(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// Block light from the dynamic lights at a point `rel` (eye-relative, as
// the camera uniform's lights are), in block-light levels.
float native_dynamic_level(vec3 rel) {
    int count = int(dyn_info.x);
    float best = 0.0;
    for (int i = 0; i < count; i++) {
        vec4 l = dyn_lights[i];
        vec3 d = l.xyz - rel;
        float d2 = dot(d, d);
        if (d2 < l.w * l.w) best = max(best, l.w - sqrt(d2));
    }
    return best;
}

// Colour of an emissive material class.
vec3 emissive_tint(uint cls) {
    if (cls == MAT_EMIT_CYAN) return vec3(0.40, 0.85, 1.00);
    if (cls == MAT_EMIT_PURPLE) return vec3(0.72, 0.42, 1.00);
    if (cls == MAT_EMIT_RED) return vec3(1.00, 0.28, 0.20);
    return vec3(1.00, 0.74, 0.40);
}

// The look: a warm filmic curve with lifted shadows and a little vibrance,
// from linear HDR to the gamma-space values the framebuffer holds.
vec3 native_tonemap(vec3 c) {
    c *= style.y;
    float l = luma(c);
    c = mix(vec3(l), c, style.z);
    vec3 t = 1.0 - exp(-c * 1.15);
    float tl = luma(t);
    t = mix(t, vec3(tl), smoothstep(0.82, 1.0, tl) * 0.35);
    t = t + 0.010 * (1.0 - t);
    return pow(clamp(t, 0.0, 1.0), vec3(1.0 / 2.2));
}

// Saturation of a colour, 0 grey to 1 pure.
float saturation_of(vec3 c) {
    float hi = max(c.r, max(c.g, c.b));
    return hi > 1e-4 ? (hi - min(c.r, min(c.g, c.b))) / hi : 0.0;
}

// Lighting of a surface in linear HDR: the sun's direction (`shade` is its
// shadow, 1 lit to 0 shadowed), sky light, warm block light and the dynamic
// lights, then what the material adds: light through leaves and plants, a
// sun and sky sheen on metal, glass and ice, and self-lit emissives and ore
// veins (no bloom pass; they are just bright). `light` is (block, sky) in
// 0..1, `rel` the eye-relative position.
vec3 native_light(vec3 albedo, vec3 n, vec2 light, float ao, vec3 rel, uint cls, float shade) {
    vec3 l = light_dir.xyz;
    vec3 view = normalize(rel); // from the eye to the surface
    float vivid = style.x;
    bool foliage = cls == MAT_LEAVES || cls == MAT_PLANT;
    float wrap = foliage ? 0.2 : 0.0;
    float ndl = clamp((dot(n, l) + wrap) / (1.0 + wrap), 0.0, 1.0);
    // Eternal: a low sun (sunrise, sunset) is still a strong light: surfaces it
    // reaches get a floor on their cosine so lit ground reads bright and
    // golden, and the shadow edge, not the cosine, makes the contrast.
    float low_sun = (1.0 - smoothstep(0.04, 0.40, l.y)) * step(-0.05, sun_dir.w);
    if (ndl > 0.0) ndl = mix(ndl, max(ndl, 0.25 + 0.20 * vivid), low_sun * smoothstep(0.0, 0.08, ndl));
    float sky = light.y;
    float sky_gate = smoothstep(0.30, 0.85, sky);
    vec3 sun = light_color.rgb * ndl * sky_gate * shade;
    // Faces turned from the sky get little of it.
    float hemi = 0.58 + 0.42 * n.y;
    // Daytime shade is a soft cool grey; night keeps its full blue. By day
    // the sky fill is held down (Vivid further) so cast shadows and faces
    // out of the sun read dark, like the references.
    float day_fill = mix(1.0, mix(0.62, 0.50, vivid), light_color.w);
    day_fill *= 1.0 - 0.40 * low_sun; // Eternal: dark, crisp shadows at a low sun
    vec3 sky_amb = mix(vec3(luma(ambient.rgb)), ambient.rgb, mix(0.8, 0.55, light_color.w)) * 1.25 * hemi * (sky * sky) * day_fill;
    float block = light.x;
    if (dyn_info.x > 0.5) block = max(block, native_dynamic_level(rel) / 15.0);
    // Close to vanilla's reach: a torch (level 14) fades out over about as
    // many blocks, warm, and never blows past white next to the flame.
    vec3 block_light = block_tint.rgb * pow(block, 5.0) * 3.6;
    // Vertex AO bites hard into the sky fill, less into direct sun.
    float ao_sky = ao * ao;
    float ao_sun = mix(0.55, 1.0, ao);
    // Walls out of the sun still catch bounced light.
    vec3 fill = light_color.rgb * 0.08 * (1.0 - abs(n.y)) * sky_gate * sky;
    float occlusion = ao_sun;
    vec3 lit = sun * ao_sun + (sky_amb + fill) * mix(0.25, 1.0, ao_sky) + block_light * ao_sun
        + ambient.w * (world.x < 0.5 ? vec3(1.0) : world.x < 1.5 ? vec3(1.0, 0.70, 0.46) : vec3(0.42, 0.26, 1.0)); // Eternal: the Nether's floor glow is warm, the End's violet
    vec3 diffuse_albedo = cls == MAT_METAL ? albedo * 0.6 : albedo;
    vec3 result = diffuse_albedo * (foliage ? 0.85 : 1.0) * lit;

    // Light through leaves and plants when the sun is behind them.
    if (foliage) {
        float toward = clamp(dot(view, l), 0.0, 1.0);
        float through = (0.04 + 0.96 * pow(toward, 2.0)) * sky_gate * mix(1.0, shade, 0.7);
        // Eternal: leaves seen against a low sun are dark silhouettes with a faint rim.
        through *= 1.0 - 0.88 * low_sun;
        vec3 glow = albedo * mix(vec3(1.0), vec3(1.15, 1.3, 0.55), 0.6);
        result += glow * light_color.rgb * through * (1.0 + 0.3 * vivid) * occlusion;
    }

    // A sun highlight and a sky sheen on shiny materials; roughness per class.
    float shininess = 0.0;
    float strength = 0.0;
    vec3 tint = vec3(1.0);
    if (cls == MAT_METAL) {
        shininess = 14.0; strength = 0.55; tint = mix(vec3(0.7), albedo * 1.6, 0.8);
    } else if (cls == MAT_GLASS) {
        shininess = 120.0; strength = 0.9;
    } else if (cls == MAT_ICE) {
        shininess = 60.0; strength = 0.5;
    }
    if (strength > 0.0) {
        vec3 h = normalize(l - view);
        float spec = pow(max(dot(n, h), 0.0), shininess) * (shininess + 8.0) * 0.04;
        float fresnel = 0.25 + 0.75 * pow(1.0 - clamp(dot(n, -view), 0.0, 1.0), 4.0);
        vec3 refl = reflect(view, n);
        vec3 env = mix(sky_horizon.rgb, sky_zenith.rgb, clamp(refl.y, 0.0, 1.0));
        env = max(env, ambient.rgb) * (sky * sky);
        float sheen = cls == MAT_METAL ? 0.45 : 0.18;
        result += tint * strength * (light_color.rgb * spec * sky_gate * shade + env * sheen * fresnel);
    }

    // Self-lit: warm, cyan, purple and red emissives, and ore veins, picked
    // out by how much more colourful they are than the stone around them.
    if (cls >= MAT_EMIT_WARM && cls <= MAT_EMIT_RED) {
        float glow = smoothstep(0.25, 0.65, luma(albedo));
        result += albedo * emissive_tint(cls) * (0.5 + 2.2 * glow) * (1.0 + 0.3 * vivid);
    } else if (cls == MAT_ORE) {
        float vein = smoothstep(0.20, 0.45, saturation_of(albedo)) * step(0.02, luma(albedo));
        result += albedo * vein * (0.5 + 0.45 * vivid) * block_tint.w;
    }
    return result;
}

#endif
