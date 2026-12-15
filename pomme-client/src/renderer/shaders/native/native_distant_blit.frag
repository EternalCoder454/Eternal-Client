#version 450

// Eternal: distant terrain's image laid into the frame while the native
// shader draws. native_distant.frag left the image unlit (albedo only), so
// this pass lights it with the same model the chunks get in
// native_deferred.frag (`native_light`: sun, sky ambient, the night
// ambient), unshadowed since the shadow map ends before distant terrain
// does (native_shadow fades to 1 at its edge, so nothing pops), then hazes
// and grades it as native_tonemap.frag does: the same haze curve, vanilla's
// last-blocks band, `native_fog_color` and `look_tonemap`. Overworld only;
// the Nether, the End and underwater take vanilla's fog as the chunks do.
// The depth carry-over, crossfade and far fade are distant_blit.frag's.
// Reads native_common.glsl and native_atmosphere.glsl, never edits them.

#define NATIVE_SKY_SET 2
#include "native/native_common.glsl"
#include "native/native_atmosphere.glsl"
#include "fog.glsl"

layout(push_constant) uniform BlitPc {
    // The inverse of the view projection distant terrain drew with.
    mat4 inverse_distant_view_proj;
    // The fade: `alpha *= 1 - saturate(distance * fade.y + fade.x)`; then
    // a pixel's width in blocks a block away, and the occlusion's strength.
    vec4 fade;
    // The crossfade, where it starts and ends across, 0 for none.
    vec4 crossfade;
};

layout(set = 1, binding = 0) uniform texture2D distant_color;
layout(set = 1, binding = 1) uniform texture2D distant_depth;
layout(set = 1, binding = 2) uniform sampler distant_sampler;

layout(location = 0) in vec2 v_uv;

layout(location = 0) out vec4 out_color;

const float AO_RADIUS_PIXELS = 16.0;
const int AO_SAMPLES = 16;

// The point drawn at `pixel`, camera-relative, or false where the chunks
// drew or nothing did.
bool point_at(ivec2 pixel, ivec2 size, out vec3 point) {
    pixel = clamp(pixel, ivec2(0), size - 1);
    float depth = texelFetch(sampler2D(distant_depth, distant_sampler), pixel, 0).r;
    vec2 ndc = (vec2(pixel) + 0.5) / vec2(size) * 2.0 - 1.0;
    vec4 clip = inverse_distant_view_proj * vec4(ndc, depth, 1.0);
    point = clip.xyz / clip.w;
    return depth != 0.0 && depth != 1.0;
}

// The surface's normal from its neighbours' depth (the flatter side, so
// edges keep theirs), facing the eye.
vec3 depth_normal(ivec2 pixel, ivec2 size, vec3 point) {
    vec3 left, right, down, up;
    bool has_left = point_at(pixel - ivec2(1, 0), size, left);
    bool has_right = point_at(pixel + ivec2(1, 0), size, right);
    bool has_down = point_at(pixel - ivec2(0, 1), size, down);
    bool has_up = point_at(pixel + ivec2(0, 1), size, up);
    vec3 dx = right - point;
    if (!has_right || has_left && length(point - left) < length(dx)) {
        dx = point - left;
    }
    vec3 dy = up - point;
    if (!has_up || has_down && length(point - down) < length(dy)) {
        dy = point - down;
    }
    vec3 normal = normalize(cross(dx, dy));
    if (dot(normal, point) > 0.0) {
        normal = -normal;
    }
    return normal;
}

// Screen-space ambient occlusion as distant_blit.frag's: how much light
// reaches `pixel` past the terrain around it, 0 to 1.
float ambient_occlusion(ivec2 pixel, ivec2 size, vec3 point, vec3 normal) {
    float radius = AO_RADIUS_PIXELS * fade.z * length(point);
    float turn = fract(52.9829189 * fract(dot(vec2(pixel), vec2(0.06711056, 0.00583715))));
    float occlusion = 0.0;
    for (int i = 0; i < AO_SAMPLES; i++) {
        float t = (float(i) + 0.5) / float(AO_SAMPLES);
        float angle = (float(i) * 2.39996323 + turn * 6.2831853);
        vec2 offset = vec2(cos(angle), sin(angle)) * sqrt(t) * AO_RADIUS_PIXELS;
        vec3 sample_point;
        if (!point_at(pixel + ivec2(offset), size, sample_point)) {
            continue;
        }
        vec3 to = sample_point - point;
        float reach = length(to);
        if (reach < 0.001) {
            continue;
        }
        float falloff = clamp(1.0 - reach / radius, 0.0, 1.0);
        occlusion += max(dot(normal, to / reach) - 0.15, 0.0) * falloff;
    }
    return clamp(1.0 - fade.w * occlusion * 2.0 / float(AO_SAMPLES), 0.0, 1.0);
}

void main() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    ivec2 size = textureSize(sampler2D(distant_depth, distant_sampler), 0);
    float depth = texelFetch(sampler2D(distant_depth, distant_sampler), pixel, 0).r;
    // 0 where the chunks drew (distant_setup.frag), 1 where nothing did.
    if (depth == 0.0 || depth == 1.0) {
        discard;
    }
    vec4 point = inverse_distant_view_proj * vec4(v_uv * 2.0 - 1.0, depth, 1.0);
    vec3 rel = point.xyz / point.w;
    // The crossfade's nearer depth, as distant_blit.frag.
    vec3 depth_at = rel;
    if (crossfade.y > 0.0 && length(rel.xz) > crossfade.x - 1.0) {
        depth_at -= normalize(rel) * (1.0 + 0.04 * length(rel));
    }
    vec4 clip = view_proj * vec4(depth_at, 1.0);
    gl_FragDepth = min(clip.z / clip.w, 1.0 - 2.0 / 16777215.0);

    vec4 color = texelFetch(sampler2D(distant_color, distant_sampler), pixel, 0);
    if (color.a == 0.0) {
        discard;
    }
    bool overworld = world.x < 0.5 && world.z < 0.5;
    bool under = world.z > 0.5;
    vec3 ray = normalize(rel);
    vec3 normal = depth_normal(pixel, size, rel);
    float ao = fade.w > 0.0 ? ambient_occlusion(pixel, size, rel, normal) : 1.0;
    // Fully sky-lit, no block light, unshadowed.
    vec3 hdr = native_light(pow(soften_far_white(color.rgb), vec3(2.2)), normal, vec2(0.0, 1.0), ao, rel, MAT_MATTE, 1.0);

    float dist = length(rel);
    float fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    if (!overworld) {
        if (under) {
            vec3 under_fog = vec3(0.26, 0.46, 0.70) * mix(0.35, 1.0, light_color.w);
            vec3 absorbed = hdr * exp(-vec3(0.16, 0.05, 0.02) * dist);
            color.rgb = apply_fog(look_tonemap(absorbed, gl_FragCoord.xy), fog, under_fog);
        } else {
            color.rgb = apply_fog(look_tonemap(hdr, gl_FragCoord.xy), fog, fog_color.rgb);
        }
    } else {
        // native_tonemap.frag's haze, on the same distance.
        float rd = max(fog_color.w, 96.0);
        float hd = min(dist / rd, 2.5);
        float haze = 0.55 * pow(hd, 2.1) * (1.0 + 1.2 * time_rain.y);
        fog = max(linear_fog_value(max(length(rel.xz), abs(rel.y)), camera_pos.w, fog_color.w), haze);
        vec3 hazed = mix(hdr, native_fog_color(ray), clamp(fog, 0.0, 1.0));
        hazed = native_clouds_over_terrain(hazed, ray, dist); // Eternal: Classic's clouds in front of distant terrain
        color.rgb = look_tonemap(hazed, gl_FragCoord.xy);
    }
    color.a *= 1.0 - clamp(length(rel.xz) * fade.y + fade.x, 0.0, 1.0);
    out_color = color;
}
