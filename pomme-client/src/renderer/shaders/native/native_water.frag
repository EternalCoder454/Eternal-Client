#version 450

#include "atlas_sprite.glsl"
#include "native/native_common.glsl"
#define NATIVE_SHADOW_SET 2
#define NATIVE_SHADOW_MAP_BINDING 3
#define NATIVE_SHADOW_SAMPLER_BINDING 4
#include "native/native_shadow_sample.glsl"
#define NATIVE_SKY_SET 2
#include "native/native_atmosphere.glsl"
#include "native/native_water.glsl"
#include "fog.glsl"

layout(location = 0) in vec2 v_sprite_uv;
layout(location = 2) in vec3 v_tint;
layout(location = 3) in vec2 v_light;
layout(location = 4) flat in uint v_face;
layout(location = 5) flat in uint v_entity;
layout(location = 6) in float v_ao;
layout(location = 7) in vec3 v_rel;

layout(location = 0) out vec4 out_color;

// Translucent terrain (water, glass, ice), lit like the deferred pass and
// tonemapped here, since it blends over the already tonemapped scene.
// Water: the biome colour, depth absorption from the lit scene's distances,
// normal-only waves, Fresnel with sky and screen-space reflections, and a
// shadowed sun glint. Glass and ice keep vanilla's texture and gain a light
// Fresnel and glint.
void main() {
    vec4 tex = sample_atlas(v_sprite_uv);
    if (tex.a < 0.1) discard;
    uint cls = material_of(v_entity) & 0xffu;
    vec3 albedo = pow(tex.rgb * v_tint, vec3(2.2));
    const vec3 NORMALS[7] = vec3[7](
        vec3(0.0, 1.0, 0.0), vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0),
        vec3(0.0, 0.0, -1.0), vec3(0.0, 0.0, 1.0), vec3(-1.0, 0.0, 0.0),
        vec3(1.0, 0.0, 0.0));
    vec3 n = NORMALS[min(v_face, 6u)];
    float dist = length(v_rel);
    vec3 view = v_rel / max(dist, 1e-4);
    bool submerged = world.z > 0.5;
    bool overworld = world.x < 0.5;
    bool rich = water.x > 0.5;

    if (cls == MAT_WATER && n.y > 0.5 && !submerged) {
        vec2 wp = (world_eye() + v_rel).xz;
        n = wave_normal(wp, dist);
    }
    // Eternal: every use of the shadow is scaled by the sky light's gate
    // (0 at or under 0.25; native_light's own gate is 0 under 0.30).
    float shade = v_light.y > 0.25 ? native_shadow(v_rel, NORMALS[min(v_face, 6u)]) : 1.0;
    float sky_light = smoothstep(0.25, 0.9, v_light.y);
    vec3 refl_dir = reflect(view, n);
    float cos_v = max(dot(n, -view), 0.0);

    vec3 hdr;
    float alpha;
    if (cls == MAT_WATER) {
        if (submerged) {
            // Seen from below: the biome colour, lit, no reflections.
            hdr = native_light(albedo * vec3(0.55, 0.8, 1.0), n, v_light, v_ao, v_rel, MAT_MATTE, 1.0);
            alpha = max(tex.a, 0.55);
        } else {
            vec4 behind = scene_at(ivec2(gl_FragCoord.xy));
            // How much water the view ray crosses before the opaque scene; the
            // sky counts as deep.
            float thick = behind.a > 0.0 ? max(behind.a - dist, 0.0) : 48.0;
            float depth_k = rich ? 0.50 : 0.42;
            float a_abs = mix(0.26, 0.95, 1.0 - exp(-thick * depth_k));
            // The water's own colour: vanilla's biome tint, darker with depth.
            vec3 biome = pow(clamp(v_tint, 0.0, 1.0), vec3(2.2));
            vec3 ratio = clamp(biome / vec3(0.047, 0.18, 0.77), vec3(0.4), vec3(2.5));
            vec3 body = mix(vec3(0.020, 0.050, 0.085), vec3(0.007, 0.020, 0.040),
                            1.0 - exp(-thick * 0.12)) * ratio;
            vec3 inscatter = native_light(body, vec3(0.0, 1.0, 0.0), v_light, v_ao, v_rel, MAT_MATTE, 1.0);
            if (overworld) inscatter += biome * light_color.rgb * 0.05 * shade * sky_light;

            float F = fresnel(cos_v, 0.02);
            F = clamp(F * (rich ? 1.0 : 0.85), 0.0, 1.0);
            vec3 refl = water_sky(refl_dir) * sky_light;
            if (water.y > 0.5 && refl_dir.y > 0.0) {
                vec4 ssr = water_ssr(v_rel, refl_dir, ign(gl_FragCoord.xy));
                refl = mix(refl, ssr.rgb, ssr.a);
            }
            // The sun's glint, shadowed.
            float glint = 0.0;
            {
                float sharp = rich ? 900.0 : 320.0;
                float spec = pow(max(dot(refl_dir, light_dir.xyz), 0.0), sharp);
                glint = spec * (sharp + 8.0) / 25.0 * (rich ? 0.55 : 0.6);
            }
            vec3 sun_glint = light_color.rgb * glint * shade * sky_light * (0.3 + 0.7 * F);

            alpha = a_abs + F - a_abs * F;
            vec3 numer = inscatter * a_abs * (1.0 - F) + refl * F + sun_glint;
            hdr = numer / max(alpha, 1e-3);
            alpha = clamp(alpha, 0.0, 1.0);
        }
    } else {
        // Glass and ice: vanilla's texture, a light Fresnel and a glint.
        vec3 lit = native_light(albedo, n, v_light, v_ao, v_rel, cls, shade);
        float f0 = cls == MAT_ICE ? 0.05 : 0.04;
        float F = fresnel(max(dot(n, -view), 0.0), f0);
        if (!submerged) {
            lit += water_sky(refl_dir) * F * sky_light * (cls == MAT_ICE ? 0.9 : 0.7);
            float sharp = 200.0;
            float spec = pow(max(dot(refl_dir, light_dir.xyz), 0.0), sharp);
            lit += light_color.rgb * spec * (sharp + 8.0) / 25.0 * 0.35 * shade * sky_light;
        }
        hdr = lit * 0.45;
        alpha = clamp(tex.a + F * 0.6, 0.0, 1.0);
    }
    vec3 color = look_tonemap(hdr, gl_FragCoord.xy);
    float fog = total_fog_value(v_rel, fog_env, camera_pos.w, fog_color.w);
    out_color = vec4(apply_fog(color, fog, fog_color.rgb), alpha);
}
