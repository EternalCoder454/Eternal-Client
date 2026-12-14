// Eternal: Dynamic Lights. Include after camera_ubo.glsl and lightmap.glsl.
// A point `rel` (relative to the camera) takes the brightest of the camera
// uniform's sources, each falling one block light level a block.
float dynamic_block_level(vec3 rel) {
    int count = int(dyn_info.x);
    float best = 0.0;
    for (int i = 0; i < count; i++) {
        vec4 l = dyn_lights[i];
        best = max(best, l.w - distance(l.xyz - camera_pos.xyz, rel));
    }
    return best;
}

// `light_lane_color` with the block light raised by the dynamic lights.
vec4 light_lane_color_dyn(float lane, vec3 rel) {
    if (lane < 0.0 || dyn_info.x < 0.5) return light_lane_color(lane);
    vec2 l = vec2(mod(lane, 256.0), floor(lane / 256.0));
    l.x = max(l.x, dynamic_block_level(rel) * 16.0);
    return sample_lightmap(l);
}
