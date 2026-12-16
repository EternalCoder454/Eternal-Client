#version 450

// Distant terrain's depth target starts at the near plane wherever the
// chunks drew something, so distant terrain draws only where they didn't.
// The depth alone marks those pixels, the swapchain depth having no stencil.
// Eternal: but over the crossfade before the render distance's edge, a
// share of chunk pixels growing to all is left unmarked in a dither, for
// distant terrain to draw over (distant_blit.frag), as Distant Horizons
// thins the chunks out into its terrain.

layout(push_constant) uniform SetupPc {
    // The inverse of the camera's view projection.
    mat4 inverse_view_proj;
    // The crossfade: where it starts and ends across, 0 for none; z: 1 when
    // the depth's rows run bottom-up (Eternal: a shader pack's).
    vec4 crossfade;
};

layout(set = 0, binding = 0) uniform texture2D frame_depth;
layout(set = 0, binding = 1) uniform sampler depth_sampler;

layout(location = 0) out vec4 out_color;

// A 4x4 Bayer threshold, between 0 and 1.
float bayer(ivec2 pixel) {
    const float matrix[16] = float[](0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (matrix[(pixel.y & 3) * 4 + (pixel.x & 3)] + 0.5) / 16.0;
}

void main() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    ivec2 source = pixel;
    if (crossfade.z > 0.5) {
        source.y = textureSize(sampler2D(frame_depth, depth_sampler), 0).y - 1 - pixel.y;
    }
    float depth = texelFetch(sampler2D(frame_depth, depth_sampler), source, 0).r;
    if (depth == 1.0) {
        discard;
    }
    if (crossfade.y > 0.0) {
        vec2 size = vec2(textureSize(sampler2D(frame_depth, depth_sampler), 0));
        vec4 point = inverse_view_proj * vec4((vec2(pixel) + 0.5) / size * 2.0 - 1.0, depth, 1.0);
        float across = length(point.xz / point.w);
        if (clamp((across - crossfade.x) / (crossfade.y - crossfade.x), 0.0, 1.0) > bayer(pixel)) {
            discard;
        }
    }
    gl_FragDepth = 0.0;
    out_color = vec4(0.0);
}
