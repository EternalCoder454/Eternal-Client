// Eternal (2026-12-16): the terrain's quad records (`PackedQuad`, 14 words a
// quad), read by `gl_VertexIndex` (it includes the draw's base vertex, the
// section's place in its arena): the quad is the index's `>> 2`, the corner
// its `& 3`. Fills the values the vertex attributes used to give, decoded
// exactly as the attribute formats did (unorm16 positions, unorm8 light,
// tint and shades).
layout(std430, set = TERRAIN_QUAD_SET, binding = TERRAIN_QUAD_BINDING) readonly buffer TerrainQuads {
    uint terrain_words[];
};

vec2 in_pos_xy;
float in_pos_z;
uint in_uv;
uint in_sprite;
vec4 in_light_tint;
vec4 in_shade;

void fetch_terrain_vertex() {
    uint vertex = uint(gl_VertexIndex);
    uint quad = (vertex >> 2u) * 14u;
    uint corner = quad + 2u + (vertex & 3u) * 3u;
    uint r0 = terrain_words[quad];
    uint r1 = terrain_words[quad + 1u];
    uint a = terrain_words[corner];
    uint b = terrain_words[corner + 1u];
    in_uv = terrain_words[corner + 2u];
    in_pos_xy = vec2(float(a & 0xFFFFu), float(a >> 16u)) / 65535.0;
    in_pos_z = float(b & 0xFFFFu) / 65535.0;
    in_sprite = r0 & 0xFFFFu;
    in_light_tint = vec4(
        float((b >> 16u) & 0xFFu),
        float(r1 & 0xFFu),
        float((r1 >> 8u) & 0xFFu),
        float((r1 >> 16u) & 0xFFu)) / 255.0;
    in_shade = vec4(float(b >> 24u), float(r1 >> 24u), 0.0, 0.0) / 255.0;
}
