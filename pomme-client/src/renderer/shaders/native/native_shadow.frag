#version 450
// Eternal native shader: the cutout layer's shadow caster. Leaves and
// plants cast through their holes; depth is written by the pipeline.

#include "atlas_sprite.glsl"

layout(location = 0) in vec2 v_sprite_uv;
layout(location = 1) flat in uint v_sprite;

void main() {
    if (sample_atlas_sprite(v_sprite_uv, v_sprite).a < 0.5) discard;
}
