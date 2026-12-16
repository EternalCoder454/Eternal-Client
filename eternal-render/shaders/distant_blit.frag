#version 450

// Distant terrain's image laid into the frame, its depth carried over from
// the distant projection to the camera's so what's drawn after still sorts
// against it, fogged like the chunks and faded out over the last tenth of
// its distance. Eternal: and shaded by ambient occlusion worked out from
// its depth alone (screen-space, as Voxy and Distant Horizons do), and
// hazed with distance.

#include "camera_ubo.glsl"
#include "fog.glsl"

layout(push_constant) uniform BlitPc {
    // The inverse of the view projection distant terrain drew with.
    mat4 inverse_distant_view_proj;
    // The fade: `alpha *= 1 - saturate(distance * fade.y + fade.x)`; then
    // a pixel's width in blocks a block away, and the occlusion's strength.
    vec4 fade;
    // Eternal: the crossfade, where it starts and ends across, 0 for none.
    vec4 crossfade;
};

layout(set = 1, binding = 0) uniform texture2D distant_color;
layout(set = 1, binding = 1) uniform texture2D distant_depth;
layout(set = 1, binding = 2) uniform sampler distant_sampler;

layout(location = 0) in vec2 v_uv;

layout(location = 0) out vec4 out_color;

// How far toward the fog's colour the far edge goes.
const float HAZE = 0.6;

// The ambient occlusion's reach on screen, in pixels, and its samples.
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

// How much light reaches `pixel` past the terrain around it, 0 to 1: the
// surface's normal from its neighbours' depth (the flatter side, so edges
// keep theirs), then samples in a disc around it, each that rises over the
// surface toward the normal shading it, less with distance.
float ambient_occlusion(ivec2 pixel, vec3 point) {
    ivec2 size = textureSize(sampler2D(distant_depth, distant_sampler), 0);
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
    float distance = length(point);
    float radius = AO_RADIUS_PIXELS * fade.z * distance;
    // Interleaved gradient noise turns the spiral a pixel at a time.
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
    float depth = texelFetch(sampler2D(distant_depth, distant_sampler), pixel, 0).r;
    // 0 where the chunks drew (distant_setup.frag), 1 where nothing did.
    if (depth == 0.0 || depth == 1.0) {
        discard;
    }
    vec4 point = inverse_distant_view_proj * vec4(v_uv * 2.0 - 1.0, depth, 1.0);
    vec3 rel = point.xyz / point.w;
    // Eternal: over the crossfade, where the chunks were thinned out
    // (distant_setup.frag), distant terrain is brought nearer, to pass the
    // depth of the chunk it takes the place of and keep their water off its
    // own; more the farther, where a surface a block off along y lies
    // blocks off along a glancing view.
    vec3 depth_at = rel;
    if (crossfade.y > 0.0 && length(rel.xz) > crossfade.x - 1.0) {
        depth_at -= normalize(rel) * (1.0 + 0.04 * length(rel));
    }
    vec4 clip = view_proj * vec4(depth_at, 1.0);
    // Kept just inside the far plane, where the chunks' depth clears to.
    gl_FragDepth = min(clip.z / clip.w, 1.0 - 2.0 / 16777215.0);

    vec4 color = texelFetch(sampler2D(distant_color, distant_sampler), pixel, 0);
    if (color.a == 0.0) {
        discard;
    }
    if (fade.w > 0.0) {
        color.rgb *= ambient_occlusion(pixel, rel);
    }
    float fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    color.rgb = apply_fog(color.rgb, fog, fog_color.rgb);
    // Eternal: aerial perspective, as Distant Horizons' far fog: land
    // shades toward the fog's colour from 40% of the way to where it ends,
    // so the far edge melts into the sky rather than stopping.
    if (fade.y > 0.0) {
        float end = (1.0 - fade.x) / fade.y;
        float haze = clamp((length(rel.xz) - 0.4 * end) / (0.6 * end), 0.0, 1.0);
        color.rgb = mix(color.rgb, fog_color.rgb, haze * haze * (3.0 - 2.0 * haze) * HAZE);
    }
    color.a *= 1.0 - clamp(length(rel.xz) * fade.y + fade.x, 0.0, 1.0);
    out_color = color;
}
