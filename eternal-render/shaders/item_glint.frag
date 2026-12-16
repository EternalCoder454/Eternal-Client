#version 450

// Eternal: vanilla `glint.fsh` over a foil item's mesh. The instance overlay
// carries `TextureTransform.setupGlintTexturing`'s scroll (x, y) and scale,
// and the glint strength; the texture repeats, as vanilla's glint does.

layout(set = 1, binding = 0) uniform texture2D glint_texture;
layout(set = 1, binding = 1) uniform sampler glint_texture_sampler;

layout(location = 0) in vec2 v_tex_coords;
layout(location = 1) in float v_light;
layout(location = 2) in vec4 v_tint;
layout(location = 3) in float v_fog;
layout(location = 4) in vec3 v_fog_color;
layout(location = 5) flat in vec4 v_world_light;
layout(location = 6) flat in vec4 v_overlay;

layout(location = 0) out vec4 out_color;

// `rotateZ(PI / 18)`.
const float ANGLE = 0.17453292;

void main() {
    vec2 uv = v_tex_coords * v_overlay.z;
    uv = mat2(cos(ANGLE), sin(ANGLE), -sin(ANGLE), cos(ANGLE)) * uv;
    uv += vec2(-v_overlay.x, v_overlay.y);
    vec4 color = texture(sampler2D(glint_texture, glint_texture_sampler), fract(uv));
    if (color.a < 0.1) discard;
    float fade = (1.0 - v_fog) * v_overlay.w;
    out_color = vec4(color.rgb * fade, color.a);
}
