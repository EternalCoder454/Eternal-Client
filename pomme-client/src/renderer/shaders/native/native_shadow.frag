#version 450
// Eternal native shader: the cutout layer's shadow caster. Leaves and
// plants cast through their holes; depth is written by the pipeline.

#include "atlas_sprite.glsl"

layout(location = 0) in vec2 v_sprite_uv;

void main() {
    if (sample_atlas(v_sprite_uv).a < 0.5) discard;
}
