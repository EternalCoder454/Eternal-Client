// Eternal: Dynamic Lights. Include after camera_ubo.glsl and lightmap.glsl.
// A point `rel` (relative to the camera) takes the brightest of the camera
// uniform's sources, each falling one block light level a block.
float dynamic_block_level(vec3 rel) {
    int count = int(dyn_info.x);
    float best = 0.0;
    for (int i = 0; i < count; i++) {
        // Positions arrive camera-relative (`CameraUniform::with_dynamic_lights`).
        vec4 l = dyn_lights[i];
        vec3 d = l.xyz - rel;
        float d2 = dot(d, d);
        // Outside the radius `l.w - dist` is <= 0 and can't beat `best`.
        if (d2 < l.w * l.w) best = max(best, l.w - sqrt(d2));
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
