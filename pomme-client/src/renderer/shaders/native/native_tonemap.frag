#version 450

#include "native/native_common.glsl"
#include "native/native_atmosphere.glsl"
#include "fog.glsl"

layout(set = 1, binding = 0) uniform texture2D g_hdr;
layout(set = 1, binding = 1) uniform sampler s_linear;

layout(location = 0) out vec4 out_color;

// The lit scene and the sky, tonemapped. In the overworld the sky and its
// clouds are drawn here (alpha 0 in the HDR image marks sky), and the
// terrain fades into the sky's own horizon colour through vanilla's fog
// bands, in linear light. Under water and in the Nether and the End the
// vanilla sky shows through and vanilla's fog applies in display space.
void main() {
    vec4 h = texelFetch(sampler2D(g_hdr, s_linear), ivec2(gl_FragCoord.xy), 0);
    bool overworld = world.x < 0.5 && world.z < 0.5;
    // Eternal: under water the scene takes the water's colour: red fades first.
    bool under = world.z > 0.5;
    vec3 under_fog = vec3(0.26, 0.46, 0.70) * mix(0.35, 1.0, light_color.w);
    if (under && h.a <= 0.0) {
        out_color = vec4(under_fog, 1.0);
        return;
    }
    if (h.a <= 0.0 && !overworld) discard;
    vec2 ndc = gl_FragCoord.xy * screen.zw * 2.0 - 1.0;
    vec4 far = inv_view_proj * vec4(ndc, 1.0, 1.0);
    vec3 ray = normalize(far.xyz / far.w);
    if (h.a <= 0.0) {
        out_color = vec4(look_tonemap(native_sky(ray), gl_FragCoord.xy), 1.0);
        return;
    }
    vec3 rel = ray * h.a;
    float fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    if (!overworld) {
        if (under) {
            vec3 absorbed = h.rgb * exp(-vec3(0.16, 0.05, 0.02) * h.a);
            out_color = vec4(apply_fog(look_tonemap(absorbed, gl_FragCoord.xy), fog, under_fog), 1.0);
            return;
        }
        out_color = vec4(apply_fog(look_tonemap(h.rgb, gl_FragCoord.xy), fog, fog_color.rgb), 1.0);
        return;
    }
    // Our own distance-correct haze in place of vanilla's environmental
    // band: nothing within a few dozen blocks, building towards the render
    // distance (where vanilla's own last-blocks band takes over, into the
    // same sky colour). Thicker in rain.
    float rd = max(fog_color.w, 96.0);
    float hd = min(h.a / rd, 2.5);
    float haze = 0.55 * pow(hd, 2.1) * (1.0 + 1.2 * time_rain.y);
    fog = max(linear_fog_value(max(length(rel.xz), abs(rel.y)), camera_pos.w, fog_color.w), haze);
    vec3 color = mix(h.rgb, native_fog_color(ray), clamp(fog, 0.0, 1.0));
    out_color = vec4(look_tonemap(color, gl_FragCoord.xy), 1.0);
}
