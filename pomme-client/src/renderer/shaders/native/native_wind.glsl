// Eternal native shader: waving foliage. Shared by the G-buffer terrain
// vertex shader and the shadow caster, so the shadows follow the leaves.
// No dependencies: the material numbers mirror `native_shader/materials.rs`.
//
//   vec3 native_wind(vec3 abs_pos, uint entity, vec2 sprite_uv, float seconds)
//
// `abs_pos` is the vertex's world position (the phase), `entity` the packed
// material, `sprite_uv` its sprite-local uv (v = 0 at a plant's top). Returns
// the displacement in blocks; zero for everything that doesn't wave.
#ifndef NATIVE_WIND_GLSL
#define NATIVE_WIND_GLSL

vec3 native_wind(vec3 abs_pos, uint entity, vec2 sprite_uv, float seconds) {
    uint id = entity >> 1u;
    uint cls = (id == 0u ? 0u : id - 1u) & 0xffu;
    float amp;
    if (cls == 1u) {
        amp = 0.045; // leaves: every corner drifts
    } else if (cls == 2u) {
        float up = clamp(1.0 - sprite_uv.y, 0.0, 1.0);
        amp = 0.10 * up * up; // plants: rooted at the bottom
    } else {
        return vec3(0.0);
    }
    float a = seconds * 1.7 + abs_pos.x * 0.55 + abs_pos.z * 0.40;
    float gust = sin(a) + 0.5 * sin(a * 2.3 + abs_pos.y * 0.8);
    float side = sin(a * 0.8 + 1.3 + abs_pos.y * 0.5);
    float lift = (cls == 1u) ? 0.5 * sin(a * 1.9 + 2.0) : 0.0;
    return vec3(gust * 0.55, lift, side * 0.4) * amp;
}

#endif
