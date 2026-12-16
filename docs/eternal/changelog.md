# Changelog and history

**Everything here is history, not current behaviour.** It holds dated
entries and descriptions of systems that were later removed, replaced or
superseded, and performance ideas that were measured and not kept (the
full reasoning and numbers for those are in
[PERF_DECISIONS.md](PERF_DECISIONS.md)). For how the client works now, start
at [ETERNAL.md](../../ETERNAL.md).

## Removed or replaced

### Origin as a Pomme fork (until 2026-12-15)

History: Eternal Client has been its own project since 2026-12-15. Before
that, ETERNAL.md opened with:

Eternal Client is a personal fork of [Pomme](https://github.com/PommeMC/Client)
(GPL-3.0-or-later). It adds joining Minecraft 26.4 servers and has its own
launcher. Pomme's own README describes the client underneath.

### Built-in shader removed (2026-12-15)

Eternal Classic and Eternal Vivid, the clean-room native shader, are gone at
the user's request: the client draws either vanilla or a real shader pack
(Modrinth packs in `shaderpacks/`). Removed: `renderer/native_shader/`,
`renderer/shaders/native/`, its option rows and `native_shader` settings, its
harness options, distant terrain's unlit path, and its test scripts. A saved
`shader_pack` of either old name loads as off. Its history is in git
(last commit with it: a254eb4f) and `docs/eternal/PERF_DECISIONS.md`.

### Shadow Updates (removed 2026-12-15 with the built-in shader)

- **Shadow Updates (audit 7 item 7), kept, default Smart (the user chose it); removed 2026-12-15 with the built-in shader.** Shaders tab option for Eternal Classic/Vivid: Every Frame, Smart (keep the shadow map while the snapped light-space cell, sun direction, terrain mesh revision, moving blocks and foliage tick are unchanged; the cached matrix is translated to the new eye) and Half Rate (also reuse every other frame while the eye drifts under 2 blocks). `native_shader/shadow_cache.rs`; hooks in `shadow.rs`, `native_shader/mod.rs`, `chunk/buffer.rs`. The native map holds terrain only, so entities need no care. Static GPU-heavy views: native shadow 0.30 to 0.01 ms, GPU 1.60 to 1.30 ms, 616 to 751 fps; shader packs not covered (their shadow pass draws entities and has its own matrix). `ETERNAL_SHADOW_STATS=1` logs redraws/reuses. Harness `native_shadow_updates`, script `world/shadow_updates`.

### Other removals and moves

Short notes, written when ETERNAL.md was split; the current behaviour is in
the linked docs.

- **Eternal theme (2026-12-13):** the GPUI title screen and menus were
  removed at the user's request; the menus use the Java theme, and a saved
  setting that picked the Eternal theme opens the Java theme
  ([ui.md](ui.md#menus-and-theme)). The GPUI page engine stayed, unused
  ([ui.md](ui.md#gpui-inside-the-game-removed)).
- **Plugins and Zoom's GPUI settings pages (2026-12-13):** moved into
  Settings as Java-style tabs.
- **GPUI inside the game removed (2026-12-16):** the unused `eternal-ui`
  crate and page engine; menus use `eternal-gui`
  ([ui.md](ui.md#gpui-inside-the-game-removed)).
- **Zoom (2026-12-15):** was a built-in plugin, now part of the game
  ([gameplay.md](gameplay.md#zoom)).
- **Generate Distant Terrain:** was under Video Settings > Performance; the
  Settings sidebar of 2026-12-15 put it under Experimental
  ([rendering.md](rendering.md#distant-terrain)).
- **SteelMC in process:** was the only singleplayer server until
  2026-12-15; new worlds now pick a downloaded server, Fabric by default
  ([singleplayer.md](singleplayer.md)).

### Shader packs: superseded steps

History: these described how packs drew items, outlines and clouds before
the 2026-12-16 work that draws them through the pack's own programs (see
[shaderpacks.md](shaderpacks.md)).

- **Shader packs: item entities** (`// Eternal:` hook in `renderer/mod.rs` after `pack.draw_final`): dropped and thrown items (`item`, `snowball`, and holograms built from them) weren't drawn at all with a pack on; they now draw over the pack's final image against its copied depth with vanilla lighting, as hologram text does, until a `gbuffers_*` path exists. Every other hologram kind (non-marker and small armor stands, invisible slimes and bats, area effect clouds, stacked lines, `text_display` backgrounds, shadow, billboards, scale 8) drew correctly in day, night, rain and under a roof. Known differences: big text crossing the cloud slab is cut by the pack's clouds; names seen through a roof are brighter than without a pack. Tests: `world/shaderpack_items_probe`, `world/shaderpack_holo_variants`, `world/shaderpack_holo_sky`, `world/shaderpack_holo_sky2`.

- **Late geometry with a pack:** the block outline, chunk
  borders, hitboxes and the world border draw over the pack's final image
  against its depth, as items and name tags already did (before
  2026-12-16 the outline and the weather weren't drawn at all with a pack).
  Packs whose `shaders.properties` doesn't say `clouds=off` also get
  vanilla's clouds there, as with Iris.

Sentences moved here from the shader pack entries, each superseded by the
2026-12-16 work:

- From "Items and cracks through the pack": Still drawn late over the pack's image: translucent-sheet items, player heads with a skin, item glint, the block outline, name tags, chunk borders, hitboxes, the world border and vanilla clouds, so the full-screen depth copy (`copy_depth_to`) stays.
- From "Clouds and holograms": Vanilla-style clouds through `gbuffers_clouds` aren't drawn yet.
- From "Late-pass depth right way up, and break cracks": The block-break crack overlay, never drawn with a pack, now draws in the late pass.

## Measured and dropped

History: ideas measured and not built or reverted. Diffs named here were kept
outside the repository; PERF_DECISIONS.md has the full record.

- **Greedy meshing (audit 7 item 5): measured, not built** (2026-12-14). A temporary counting pass over the mesher's quads (4 x 16-byte vertices = 64 B a quad; indices are shared) merged coplanar full-sprite quads of equal face, sprite and size, one 16x16-column per scene (bench plains, caves, foliage, ocean plus synthetic mountains, desert, village; no real worldgen, no biome tint, flat sky light, so real light and tint blocks more). Strict equality (all four corners' light, AO and tint identical, same UV orientation) removes only 24% of quads (plains 30, caves 6, foliage 31, ocean 63, mountains 10, desert 18, village 28). Ignoring light, AO and tint it would remove 48%; also ignoring UV orientation (random block rotation of grass, dirt, stone, sand and so on) 72%, so AO/light/tint blocks about 24 points and random rotation about 24 points, 28% never merges. At about 1.25M quads (2.5M triangles) at render distance 32 that is 80 MB of vertices, so strict merging saves roughly 20 MB (about 1.4% of the 1.38 GB peak) and upload bandwidth, with terrain at 0.22 ms on the GPU. Building it: a merge pass in `mesher.rs` plus a tile count per vertex (the 16-byte vertex has no spare bits, so a tile attribute or a wider vertex), `fract()` tiling in the terrain fragment shader (breaking bac75ece's per-vertex `atlas_sprite_uv` resolve), shader-pack vertex and CTM/translucent sort paths, `--mesh-hash` redefined; about 2-3 days for under 2% VRAM: not worth it.

- **Entity animation LOD (audit 7 item 8): measured, not built.** Timed `compute_variant_anim` + `compute_part_transforms_into` per entity (temporary env-gated timer, removed). `eternal_lobby_heavy`: ~0.055 ms per frame (about 5% of a 1.08 ms frame at 923 fps), `_nocull` the same, and every posed entity is within ~15 blocks (0 beyond 32 or 64). `entity_features_mobs`: 0 beyond 32. `terrain_and_entities`: far entities cost 8 ms per 5 s (about 0.002 ms per frame). Far-entity posing is far under the 0.3 ms / 10% bar, so no Entity Animation Detail option.

- **Shader-pack shadow culling (audit 7 item 3): tried and dropped.** Honoured `shadowDistanceRenderMul` (terrain reach in `cull.comp`) and `entityShadowDistanceMul` (entity shadow distance), and frustum-culled shadow block entities with the shadow frustum. Complementary Reimagined sets `shadowDistance` 192 and neither multiplier (`shadowDistanceRenderMul` -1, `entityShadowDistanceMul` 1), so the first piece changes nothing for it, and the scenes have few block entities: `perf/eternal_gpu_heavy_pack` pack shadow 0.78 ms and `perf/eternal_shadow_pack` 0.64 ms identical base and head (two runs each), screenshot diffs within base-vs-base noise. Diff kept in `~/.cache/eternal-dev/reverted/shadow_cull.diff`; worth re-applying if a pack that sets the multiplier matters. The terrain shadow cull already skips faces turned from the light and the shadow frustum, so a camera-extruded cull was not attempted.

- **Distant terrain AO, cheaper maths (audit 7 item 6 part A): tried and dropped.** Per-pixel rotation of a constant Vogel disc instead of per-sample `cos`/`sin`/`sqrt`, position rebuilt with one scalar `w` instead of the full mat4, `inversesqrt` for the reach, shared by both blits through a new include. Pixels matched (diffs within base-vs-base noise on `distant_terrain`, `distant_crossfade`, `eternal_native_distant`) but `perf/eternal_gpu_heavy` and `_classic` showed no change (distant 0.20/0.23-0.24 ms and total gpu 0.48/1.61 ms identical, two runs each): the blit is bound by its 20 depth fetches, not ALU. Diff kept in `~/.cache/eternal-dev/reverted/distant_ao.diff`. The half-res "Distant Terrain AO" option (part B) was not started.

- **Front-to-back draw order after the GPU cull (audit 7 item 2): tried and dropped.** Split each arena segment into 4 near-to-far buckets (`cull.comp` appended per bucket, `draw_indirect` drew bucket by bucket across arenas). On `perf/eternal_gpu_heavy*` (perf profile, one run each) the terrain stamp went 0.24 to 0.23 and 0.24 to 0.21 ms, the native G-buffer 0.72 to 0.73 and 0.62 to 0.65 ms, the pack G-buffers 1.40 to 1.38 and 1.29 to 1.29 ms: within noise, so the draw order is not what early-Z is waiting on here. Diff in `~/.cache/eternal-dev/reverted/cull_order.diff`.

- **Audit 6, tried and dropped** (2026-12-14): skipping the shader-pack
  opaque-depth copy (the only pack fixture, Complementary, reads
  `depthtex1`, so nothing was skipped), `Discard` stores on pack depth (every
  pack depth is read later), drawing the sky after terrain, 4-vertex entity
  shadows, a shared camera uniform (18 writes of ~1 KB, under 0.02 ms),
  skipping animate-tick lookups in sections without such blocks (~1300
  lookups a tick, no measurable gain), uploading only visible animated
  sprites (uploads already read 0.00 ms) and network scratch buffers
  (inbound packets already allocate once; the rest is test code). The perf
  scenes are CPU-bound at 1280x685 (GPU 0.26-1.5 ms), so fill-rate savings
  can't show there.

- **Distant Terrain AO option (audit 7 item 6 part B): tried and dropped.**
  A Video setting with High / Low (8 of 16 samples) / Off for the distant
  blit's AO. With distant terrain filling the view, High to Off saved only
  0.04 ms (vanilla) and 0.05 ms (Classic), Low 0.01-0.02 ms: the AO is a
  small part of the 0.20 ms `distant` stamp, which is mostly the terrain
  draw. Not worth a setting. Diff kept outside the repo.

- **Hi-Z occlusion culling, measured and not built** (audit 7 item 4, 2026-12-14): the camera cull already drops sections outside the frustum or behind the cave-visibility graph and skips faces turned away; the vanilla terrain pass is 0.21–0.22 ms GPU in `perf/eternal_gpu_heavy` views a/b (0.05 ms in the glass view), below the 0.3 ms bar where a depth pyramid could pay for its own passes. Nothing was added.
