#version 450

// Solid (opaque) terrain pass. Unlike chunk.frag this has no `discard`, so the
// driver keeps early-Z. Only fully opaque sprites are routed here.
layout(early_fragment_tests) in;

#include "fog.glsl"
#include "camera_ubo.glsl"
#include "atlas_sprite.glsl"

layout(location = 0) in vec2 v_sprite_uv;
layout(location = 1) in vec3 v_color;
layout(location = 3) in float v_visibility;
layout(location = 5) in float v_fog;

layout(location = 0) out vec4 out_color;

void main() {
    vec4 color = sample_atlas(v_sprite_uv);
    vec3 shaded =
        shade_chunk_surface(color.rgb, v_color, v_visibility, fog_color.rgb, v_fog);
    out_color = vec4(shaded, 1.0);
}
