#version 450

// A box per run of drawn chunk sections, drawn depth-only so the far side of
// each box bounds what distant terrain may draw within loaded chunks
// (distant.frag discards nearer fragments).

#include "camera_ubo.glsl"
#include "distant_section.glsl"

layout(push_constant) uniform BoundPc {
    // The camera's view projection with the distant near and far planes.
    mat4 distant_view_proj;
    // The render distance in blocks; boxes past it leave distant terrain be.
    float render_distance;
};

// Each box's section coordinates and its height in sections, with the
// sides its neighbours cover above it (gpu.rs `BoundStore`,
// `BOUND_HIDDEN_SHIFT`: bits -X, +X, -Z, +Z).
layout(set = 1, binding = 0) readonly buffer Sections {
    ivec4 sections[];
};

// Whether the box from `lo` to `hi` (camera-relative, grown a block) has a
// point within the render distance of the camera.
bool should_render(ivec3 lo, ivec3 hi) {
    vec3 nearest = mix(mix(vec3(0.0), vec3(lo), greaterThan(lo, ivec3(0))), vec3(hi), lessThan(hi, ivec3(0)))
        - camera_pos.xyz;
    return dot(nearest.xz, nearest.xz) < render_distance * render_distance
        && abs(nearest.y) < render_distance;
}

// The box's 12 triangles as corner bits, a face (-X, +X, -Y, +Y, -Z, +Z)
// to each six (gpu.rs `CUBE`).
const uint CUBE[36] = uint[36](
    0, 6, 2, 6, 0, 4, 1, 7, 5, 7, 1, 3, 0, 5, 4, 5, 0, 1, 2, 7, 3, 7, 2, 6,
    0, 3, 1, 3, 0, 2, 4, 7, 6, 7, 4, 5
);

void main() {
    ivec4 box = sections[gl_InstanceIndex];
    int height = box.w & 0xFFFF;
    int hidden = box.w >> 16;
    ivec3 origin = box.xyz * 16 - camera_block.xyz;
    ivec3 size = ivec3(16, height * 16, 16);
    if (!should_render(origin - 1, origin + size + 1)) {
        gl_Position = vec4(-100.0, -100.0, -100.0, 0.0);
        return;
    }
    // Eternal: a side its neighbour covers is never the last way out, while
    // that neighbour is drawn (its box, at least as tall, passes the render
    // distance test whenever ours moved onto it does).
    uint face = uint(gl_VertexIndex) / 6u;
    int side = face == 0u ? 0 : face == 1u ? 1 : face == 4u ? 2 : face == 5u ? 3 : -1;
    if (side >= 0 && (hidden >> side & 1) != 0) {
        ivec3 step = side == 0 ? ivec3(-16, 0, 0) : side == 1 ? ivec3(16, 0, 0)
            : side == 2 ? ivec3(0, 0, -16) : ivec3(0, 0, 16);
        if (should_render(origin + step - 1, origin + step + size + 1)) {
            gl_Position = vec4(-100.0, -100.0, -100.0, 0.0);
            return;
        }
    }
    vec3 point = vec3(origin) + cube_corner(CUBE[gl_VertexIndex]) * vec3(size);
    gl_Position = distant_view_proj * vec4(point - camera_pos.xyz, 1.0);
    // Brought a hair closer, so a face on the box's edge still counts as inside.
    gl_Position.z -= 0.0005;
}
