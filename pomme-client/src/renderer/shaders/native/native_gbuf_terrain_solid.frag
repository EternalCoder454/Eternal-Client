#version 450
// Eternal: the solid body has no discard and writes no depth.
layout(early_fragment_tests) in;
#include "native/native_gbuf_terrain_body.glsl"
