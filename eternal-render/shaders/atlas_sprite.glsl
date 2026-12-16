layout(set = 1, binding = 0) uniform texture2D atlas_texture;
layout(set = 1, binding = 1) uniform sampler atlas_sampler;
// Level-0 sprite rectangles `(x, y, width, height)` in atlas texels, indexed by
// the vertex's sprite id; index 0 is the missing tile.
layout(set = 1, binding = 2) readonly buffer SpriteRects {
    uvec4 sprite_rects[];
};

// Eternal: the sprite-local UV mapped into the atlas. Vertex stage only (it is
// affine, so the interpolated result equals the per-fragment one).
vec2 atlas_sprite_uv(vec2 sprite_uv, uint sprite) {
    uvec4 atlas_rect = sprite_rects[sprite];
    vec2 atlas_size = vec2(textureSize(sampler2D(atlas_texture, atlas_sampler), 0));
    return (vec2(atlas_rect.xy) + sprite_uv * vec2(atlas_rect.zw)) / atlas_size;
}

vec4 sample_atlas(vec2 atlas_uv) {
    return texture(sampler2D(atlas_texture, atlas_sampler), atlas_uv);
}
