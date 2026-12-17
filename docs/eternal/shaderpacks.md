# Shader packs

Eternal draws either vanilla or a real OptiFine/Iris shader pack (Modrinth
packs in `shaderpacks/`); there is no built-in shader any more (see
[changelog.md](changelog.md)). Pack parsing, the GLSL preludes per geometry
and the translation to SPIR-V are in `eternal-shaderpack`; the pack renderer is
`eternal-render/src/renderer/pipelines/shaderpack.rs`. The pack's key binds
(R reload, K toggle, O open) are under Key Binds in [ui.md](ui.md#key-binds);
resource packs' vanilla core shaders are in [resources.md](resources.md).

## Pack settings

- **Shader pack settings** (`shaderpack/settings.rs`, `ui/menu/shader_settings.rs`, small edits in `shaderpack/{options,properties,preprocess}.rs`, hooks in `ui/menu/{mod,options}.rs`, `options/video_settings.rs`, `app/core.rs`, `renderer/mod.rs`, `in_game.rs`): "Shader Settings..." on the Shaders tab opens the pack's own options screen. Options come from the pack's GLSL (`#define` toggles, `// [a b c]` value lists, `const` options), layout from `shaders.properties` (`screen`, `screen.<name>`, columns, `sliders`, profiles) and labels and tooltips from `lang/en_US.lang`. Changed values show gold; right click resets one, Reset All clears them. Values save to `shaderpacks/<pack>.txt` in OptiFine's format (non-default only, unknown lines kept), and Apply or Done rebuilds the pack once. Test: `ui/eternal_shader_settings`.

## Switching without remeshing (2026-12-15)

Since 2026-12-16 the shared terrain format is one 56-byte record per quad,
not the 20-byte vertex below (see "Terrain quad records" in
[rendering.md](rendering.md#terrain)); packs still share it with vanilla, so
switching still remeshes nothing.

Turning a shader pack on or off, or switching packs, no longer rebuilds
every chunk. Vanilla and packs share one 20-byte terrain vertex
(`PackedVertex` in `renderer/chunk/mesher.rs`): position, sprite, UV, light
and the unshaded tint, the ambient occlusion and face shade kept apart, and
the block state id (16 bits; 26.4 has 35,723 states). Vanilla's
`chunk.vert` multiplies the two shades back in. A pack's terrain shaders
look `mc_Entity` up by the state id in a storage buffer at set 2 binding 1
(`PackRenderer::write_block_states`), written from `PackBlockIds` (Iris's
`(id + 1) << 1`, the low bit set for `water`/`lava` states, which only fluid
quads take) along with the dimension's up-face shade for packs without
`oldLighting`. Before, packs used their own 24-byte vertex and every toggle
remeshed the world.

Cost, 4K, `perf/eternal_gpu_heavy` (two runs each): terrain GPU 0.54–0.57 →
0.55–0.60 ms, one of three views 1–2% fewer fps, the others the same.
Chunk arenas are 80 MB instead of 64 MB without a pack, and 80 instead of
96 MB with one. Screenshots of vanilla scenes are pixel-identical; pack
scenes differ only by their animated noise.

The harness's `terrain = "mark"` / `terrain = "kept"` checks that no
whole-world remesh (`remesh_all_columns`) happened in between. Test:
`world/shaderpack_toggle`.

## Cutout terrain alpha test

Reimagined showed distant flowers and grass as large solid squares. Cause: the
pack path ran terrain with no alpha test at all (`PackGeometry::Terrain` was
`AlphaTest::OFF`, with a TODO), while the block atlas mips keep cutout RGB
"solidified" and alpha only coverage-scaled. Near plants were fine because
mip 0 has hard alpha; at 20+ blocks the coarse mips are partly transparent, so
without a discard they drew as opaque quads. Checked and fine: `atlasSize`
(it is `atlas.size`, the real texture), `mc_midTexCoord`, the sampler and the
per-vertex UV commit bac75ece (vanilla and native paths only).
Fix: Iris's Sodium terrain tests. `AlphaTest::TERRAIN_LAYER` reads a fragment
push constant, set per layer in `renderer/mod.rs`: 0 for solid sections, 0.5
for cutout ones. A pack's own `alphaTest.<program>` still wins. Also applies
to the shadow terrain pass. Test: `world/shaderpack_plants_snow`.

## Custom images, compute programs and `at_midBlock` (2026-12-15)

Solas's coloured block light, and the parts of other packs behind
`IRIS_FEATURE_CUSTOM_IMAGES` / `IRIS_FEATURE_COMPUTE_SHADERS` (Ethereal's
voxels, Nether maps and reflections), now run for real instead of reading
zero.

- **RHI:** `TextureUsages::STORAGE_BINDING`, `BindingType::StorageImage`,
  `TextureUse::Storage` (Vulkan's `General` layout), the binding resources
  `StorageImage` and `TextureGeneral` (a storage image sampled where it
  stays), `BufferUse::AnyShader` / `ColorOutput` for global barriers,
  `dispatch_sets` (a compute dispatch with several sets), and
  `vertexPipelineStoresAndAtomics` enabled where the device has it (Solas
  writes its voxel volume from the shadow vertex shader).
- **Images** (`pipelines/shaderpack_images.rs`): one storage texture per
  `image.<name>` declaration, 2D or 3D, absolute or screen-relative (remade
  on resize), all in one set (`IMAGE_SET` = 4) every program's layout has
  when the pack declares any. `clear = true` images are cleared at the start
  of every frame, every image on its first; they stay in `General` for life,
  so passes only need a memory barrier between them. The sampler named in
  the declaration (`voxelSampler`) reads the image. The translator declares
  `layout(set = 4, binding = i, <format>) uniform <type> <name>` for each
  declared image in a storage format; an undeclared one keeps the old
  stand-in (loads read zero, stores are dropped).
- **Compute programs** (`shaderpack/compute.rs`): `<name>.csh` and
  `<name>_a.csh` to `_z.csh`, translated with the same uniforms, samplers and
  images as the other programs and compiled as a compute stage. The dispatch
  is `const ivec3 workGroups` or `const vec2 workGroupsRender` (the screen
  by default) over `layout(local_size_*) in`. They run in Iris's order:
  `setup*` once, `begin*` every frame before the shadow pass, `shadowcomp*`
  after it, and each `prepare` / `deferred` / `composite` name's compute
  programs before its full-screen one. A program that doesn't compile is
  left out with a warning.
- **`at_midBlock.xyz`:** each terrain arena's vertex buffer is bound to the
  pack's terrain programs (set 2, binding 2, one set per arena, kept by the
  arena's id and freed when unused for 16 frames). The vertex shader reads
  its quad's four corners (`gl_VertexIndex & ~3`; arena slices start on a
  quad), takes their centre, steps a quarter block inwards along the face
  normal for a face on the block's side, and points from the vertex to that
  block's centre in 64ths. Moving blocks read zero. A driver drops the reads
  when the pack doesn't use `at_midBlock`.
- **`normals` / `specular`** read a flat normal (127, 127, 255) and black,
  as Iris binds without a LabPBR resource pack, instead of white.

- **Storage buffers:** `bufferObject.<n> = <bytes>` (or `<bytes per pixel>
  true <x> <y>`, sized by the screen) in `shaders.properties` are zeroed
  device buffers at set 5, binding `n`; every `buffer` block with a
  `binding` is moved to that set. `IRIS_FEATURE_SSBO` is defined.
- **Programs compile in parallel** (2026-12-16, `PackPrograms::compile`):
  every gbuffers and full-screen program compiles on its own core, off the
  render thread as before. Complementary: 1,440 -> 230 ms; the log says
  "Shader pack <dimension> programs compiled in N ms".
- **glslang fallback:** naga's GLSL front end has no atomics at all, and its
  IR has no image compare-exchange or image atomic results. A program naga
  rejects is compiled by glslang instead (the `glslang` crate, built
  statically from source with `cc`; Vulkan 1.2, SPIR-V 1.5). Ethereal's
  `imageAtomicMax` / `imageAtomicCompSwap` programs go this way. The
  polyfills only naga needs sit behind `#ifndef POMME_GLSLANG`.
- **Mixed `uint`/`int` calls:** `min`, `max` and `clamp` with one `uint` and
  one `int` argument get exact overloads, as GLSL's implicit conversion
  picks (Solas's `max(id - 1, 1)`); naga called them ambiguous.
- **`mc_chunkFade`:** Iris provides it without a declaration; terrain and
  water read the section's fade, other programs -1.
- **Checks:** `cargo test -p eternal-shaderpack --lib fixture_packs --
  --ignored --nocapture` compiles every program of each pack in
  `tests/ingame/fixtures/shaderpacks` and lists failures (about 5 s). The
  in-game pack tests now `expect = { shader_pack = "ready" }`: a pack that
  failed used to fall back to the plain world and still pass.

- **LabPBR atlases:** when the resource packs have `<texture>_n.png` /
  `_s.png` files, the atlas build lays them out as the colour atlas (scaled
  to each sprite, first frame), with LabPBR's defaults elsewhere (normal
  128,128,255,255; specular 0). Terrain, water and particle programs read
  them as `normals` / `specular`; other programs keep the flat normal and
  black, as Iris binds the bound texture's maps. Without such files nothing
  is allocated (a 4096 atlas would cost 64 MB each).
- **`indirect.<program> = <buffer> <offset>`:** that compute program's
  workgroup counts are read from the pack's storage buffer.
- **Rain and snow with a pack** draw through its `gbuffers_weather` (or
  `gbuffers_textured_lit`, Iris's fallback) after the translucents, at
  `renderStage` `RAIN_SNOW`, with the rain or snow texture as `gtexture`.
  Packs with neither program get vanilla's weather over the final image.

Since 2026-12-16 (cracks earlier the same day):

- **Block outline** through `gbuffers_line` (fallback `gbuffers_basic`,
  Iris's `OUTLINE` stage), after the translucents
  (`PackGeometry::Lines`, `Geometry::Line`). The vertices are the vanilla
  outline's (corner, edge direction, side); the prelude widens each edge on
  screen after the pack's vertex shader, as `rendertype_lines.vsh` does,
  and pulls it slightly towards the eye. A resource pack's
  `rendertype_lines` rule (no outline on the block the camera is in) still
  applies (`shown_outline`).
- **Vanilla clouds** through `gbuffers_clouds` (fallback
  `gbuffers_textured`, `CLOUDS` stage), into the pack's buffers before
  `composite`, for packs that keep them (`PackGeometry::Clouds`,
  `Geometry::Clouds`, `CloudPipeline::draw_pack`). The prelude expands the
  same face instances as `clouds.vert`; `gtexture` is white.
- **Entities' LabPBR maps:** a mob texture's `<texture>_n.png` and
  `_s.png` from the resource packs load with it (`load_entity_pbr`) and a
  pack's `normals` / `specular` read them while that texture draws
  (`PackRenderer::pbr_sampler_set`, one sampler set per texture, cached).
  A missing one of the pair reads flat / zero, as Iris binds then. Random
  (ETF) textures and armour don't carry maps yet.

Still drawn over the pack's final image, against its depth: name tags and
sign text (their font is a texture array, which a pack's `sampler2D`
`gtexture` can't read), translucent-sheet items, skinned heads, glint,
chunk borders, hitboxes and the world border. While any of these remain,
the full-screen depth copy (`copy_depth_to`) stays.

## Iris's buffer sizes, scales, mipmaps and shadow distances (2026-12-15)

What Iris does with a pack's settings that we didn't, all in
`renderer/pipelines/shaderpack.rs` unless named:

- **`size.buffer.<name> = <w> <h>`**: a buffer sized to a fraction of the
  screen (decimal values) or in pixels; full-screen programs writing it draw
  at its size. Complementary renders its reflection buffers (colortex1,
  colortex7) at `REFLECTION_RES` (0.5) this way.
- **`IRIS_FEATURE_BLOCK_EMISSION_ATTRIBUTE`** (`shaderpack/preprocess.rs`):
  defined, with `at_midBlock.w` the block's light emission (0-15) from the
  per-state table (`shaderpack/block_ids.rs`, top four bits; `xyz` reads 0).
  Complementary only sizes its reflection buffers when it sees this feature
  (Iris 1.7+).
- **`scale.<program> = <s> [<x> <y>]`**: the program draws into that fraction
  of its buffers (Complementary's `scale.composite4 = 0.4`). GL's lower-left
  corner is row 0 in our unflipped pack passes, so the viewport starts at 0.
- **`<buffer>MipmapEnabled`**: such a buffer has a mip chain, rebuilt by
  blits from its latest contents before each program that sets it, and that
  program samples it trilinearly (Complementary: colortex0 and colortex5,
  read by its bloom). Other programs sample level 0 only.
- **`shadowDistanceRenderMul` / `entityShadowDistanceMul`**
  (`shaderpack/directives.rs`, `cull.comp` `box_extent`): the shadow pass
  draws terrain only within `shadowDistance × mul` of the eye on every axis
  (when the mul is 0 or more), and entities within `shadowDistance ×
  entityShadowDistanceMul`.
- **Shadow culling by the view** (`cull.comp` `view_planes`,
  `FrustumData::view_plane_mask`): the shadow pass also culls sections wholly
  outside any camera frustum plane whose inside faces the light; moving away
  from the light only takes them further out, so their shadows can't land in
  view (Iris culls its shadow pass by the view too). Shadow terrain 0.65 to
  0.29-0.35 ms, GPU 5.10/5.44 to 4.75/5.04 ms.
- **`RGB8_SNORM` / `RGBA8_SNORM`** buffers are 4-byte `R8G8B8A8_SNORM` where
  the device renders, blends and filters it (checked at startup), instead of
  8-byte half floats.

Measured at 4K with Complementary (`perf/user_settings_pack`, two runs each,
GPU time because the desktop shares the GPU): 8-bit buffers 5.47/5.83 to
5.36/5.68 ms; sizes, scale and shadow distances 5.43-5.49/5.77-5.84 to
5.25-5.28/5.61-5.65 ms (Composite #0, which writes the reflection buffers,
0.28 to 0.13 ms); mipmaps 5.19/5.46 to 5.05/5.40 ms (Composite #2, the
blur, 0.26 to 0.08 ms). Harness option `anisotropy` and scene
`perf/user_settings_pack_af4` run at the owner's 4x anisotropic filtering.

## Geometry through the pack, and what is drawn late

- **Items and cracks through the pack** (2026-12-16, `PackGeometry::Items` and `DamagedBlock` in `eternal-render/src/renderer/pipelines/shaderpack.rs`, `Geometry::Item` and `DamagedBlock` in `eternal-shaderpack/src/prelude.rs`): dropped and thrown items on the cutout sheet draw through the pack's `gbuffers_entities` (Iris's `ENTITIES` stage), reading `ItemVertex` with the block-entity push block, one draw per run of one tint index so tinted items (leaves, grass, potions, leather) keep their colour (`ItemEntityPipeline::draw_pack`); the block-break cracks draw through `gbuffers_damagedblock` (fallback `gbuffers_terrain`, Iris's `DESTROY` stage) with vanilla's crumbling multiply and depth offset (`BlockOverlayPipeline::draw_pack`, each face's crack UVs moved into one tile). Both now take the pack's lighting, shadows and fog instead of sitting on top of the finished image. What is still drawn late is listed at the end of [Custom images, compute programs and `at_midBlock`](#custom-images-compute-programs-and-at_midblock-2026-12-15). Checks: every fixture pack compiles both programs; `world/shaderpack_items_probe` (now with a leaves item) and `world/shaderpack_crack` pass with Complementary.

- **Fast leaves under a shader pack** (2026-12-16, `solid_copy` in `eternal-terrain/src/chunk/atlas.rs`, `MeshSink::sprite_for` in `mesher.rs`): each still leaves sprite (mipped `dark_cutout`) gets an opaque copy in the atlas, `<name>#solid`, its see-through texels dark at full alpha, and Fast leaves draw with it. Vanilla's solid pass ignores alpha, but a pack writes the texture's alpha into its buffers and its composite read the clear texels as sky, so Fast leaves showed white speckles under Complementary (the Performance, Balanced and PvP profiles turn Fast leaves on). Test: `world/shaderpack_fast_leaves` (new `fast_leaves` test option).

- **Terrain tangents and sprite centres** (`shaderpack/prelude.rs`, terrain and water vertex prelude): `at_tangent` (each face's increasing-U direction, w=1) and `mc_midTexCoord` (the centre of the sprite's atlas rect; approximate for partial-UV quads) are fed instead of zeros, so Complementary's nether portal parallax (mat 30020) samples inside its sprite and no longer vanishes depending on view angle. Holograms (a named marker armor stand and a `text_display`) drew in all 9 angles with and without the fix. Test: `world/shaderpack_holo_portal` (9 angles, shaders on and off).

- **Clouds and holograms** (`shaderpack/custom_textures.rs`, one-line hooks in `renderer/mod.rs`, `COPY_DST` on the swapchain depth in `rhi/mod.rs`): the `cloudHeight`, `eyePosition`, `relativeEyePosition` and `previousCameraPositionInt` uniforms are set; a pack's `texture.noise` and `texture.<stage>.<sampler>` images load, and `noisetex` repeats, so Complementary's volumetric clouds show. World text (text displays, name tags, sign text) draws after the pack's final pass, depth-tested against the pack's depth copied into the swapchain depth. The shadow camera's snap remainder is computed in f64, so it holds its precision far from the origin (`shadow_matrices`, test `shadow_snap_keeps_its_precision_far_out`). Vanilla-style clouds go through `gbuffers_clouds` (see above). Test: `world/shaderpack_complementary` (needs a local Complementary zip, gitignored).

- **Late-pass depth right way up, and break cracks** (`copy_depth_flipped` in `renderer/rhi/vulkan/mod.rs`, used by `shaderpack.rs` `copy_depth_to`; a `block_overlay_pipeline.draw_all` call in the late pack branch of `renderer/mod.rs`): packs render bottom-up as OpenGL does (only the final pass flips Y), but `depthtex0` was copied into the swapchain depth as-is, so text, name tags, `text_display`s and item entities drawn after `draw_final` were depth-tested against a vertically mirrored scene. Holograms were cut in the shape of the grass and trees below them, worst at the edges and up close (reported on MineKeep). The copy now reverses the rows (one mirrored `vkCmdBlitImage`, nearest filter, where the device can blit D32 depth, checked once at device creation as `DEPTH_BLIT` in `rhi/vulkan/context.rs`; otherwise one `vkCmdCopyImage` region per row. The per-row copy alone had doubled the shader-pack frame's encode time, 0.39 → 0.78 ms, and cost about 8% fps in `perf/eternal_shadow_pack`; the blit brings it back to 0.45 ms). The block-break cracks now draw through the pack's `gbuffers_damagedblock` (above). Tests: `world/shaderpack_holo_mirror` (text high on screen over leaves close below; a block in front still hides it), `world/shaderpack_crack`.

## Shadows

- **Shadow-pass face culling** (`renderer/chunk/shadow_light.rs`, `cull.comp`, `FrustumData` gains a trailing `light`, one-line hook in `renderer/mod.rs`): a shader pack's shadow cull skips, for the opaque layer, the axis face groups turned away from the light (recovered from the shadow view-projection); the unaligned group and the cutout layer, which casts through its holes, always draw. In `perf/eternal_shadow_pack` (Complementary) GPU time fell 1.69 → 1.51 ms and fps rose 12–22%, 1% lows ~45%; `world/shaderpack` shots are identical. Measured and left alone: re-sorting translucent sections by remesh shows no consistent frame spikes (`perf/eternal_translucent_walk`), and 64 dynamic lights cost terrain ~0.03 ms (`perf/eternal_dynlights_many`). `frame_times` report lines now include the max frame time.

## Distant terrain under a shader pack

- **Distant terrain under a shader pack** (2026-12-16): a pack with Distant
  Horizons programs (`dh_terrain`, `dh_water`; Complementary, Solas and
  Ethereal all have them) draws distant terrain itself, as Iris does with
  Distant Horizons. Before, distant terrain was off whenever a pack was on.
  - Culling runs as without a pack, against the pack's depth after its
    opaque terrain (`FrameDepth` in `pipelines/distant.rs`: the pack's rows
    run bottom-up, so `distant_setup.frag` flips its read). Then the drawn
    sections go through the pack's `dh_terrain` after opaque terrain, and
    the translucent ones through `dh_water` before chunk water
    (`render_pack_world` in `renderer/mod.rs`).
  - The programs read our 8-byte quads straight from distant terrain's
    buffers (`Geometry::Distant` in `eternal-shaderpack/src/prelude.rs`).
    Each face draws in its texture's average colour, tinted by biome, as
    Distant Horizons gives packs flat colour. Its `dhMaterialId` comes from
    the tint (grass, leaves, water), light (glowing) or else stone.
  - They draw into a depth of their own, `dhDepthTex` to later passes, with
    their own projection out to distant terrain's far plane: `dhProjection`,
    `dhNearPlane`, `dhFarPlane`, `dhRenderDistance`. Fragments where the
    chunks drew are dropped.
  - `DISTANT_HORIZONS` and the `DH_BLOCK_*` ids are always defined, since
    programs compile once per pack. Without distant terrain the `dh*`
    uniforms read the chunks' own values and `dhDepthTex` stays at the far
    plane, so a pack's distant code changes nothing.
  - The pack's draw uses this frame's list (`DistantBuffers::draw_listed`):
    by then the distant render has already rebuilt it, so the usual
    "last frame's opaque list" check would skip every opaque draw.
  - Packs now get Iris's `far`: the render distance in blocks
    (`GameRenderer.getRenderDistance`), not our depth far plane (four times
    that, at least 1000). Complementary's `dh_terrain` discards distant
    terrain nearer than 0.4 of `far`, so none showed within 400 blocks; its
    border fog at the chunks' edge was also missing for the same reason.
  - The band of sky where the chunks end (fixed 2026-12-16): Complementary's
    `DH_BLENDING` dithers the outer chunks away (`discard` near `far`) so
    distant terrain shows behind them. Solid terrain ran with early depth
    tests (`early_z`), which write depth even for discarded fragments, so
    the holes kept their depth and the distant pass's guard dropped distant
    terrain there. `early_z::classify_discards` sorts a program's discards:
    alpha tests only keep early tests everywhere; alpha tests plus fades by
    distance (a condition reading `fog`, `far`, a `fade` or
    `dhRenderDistance`) get them for the solid sections within
    `early_z::fade_split` (0.4 of `far`, at most 32 blocks) and the pack's
    own program for the rest. The cull pass (`cull.comp`'s
    `split_distance`) writes those far sections into a second half of the
    solid and cutout draw buffers (`chunk::buffer::Band`). Complementary's
    two fades: `DH_BLENDING`'s `exp(-3 (d / far)^16)`, about one fragment
    in a million at 0.4 `far`, and its snow flicker fix (`snowFadeOut`),
    none within 32 blocks. Any other discard keeps the late test
    everywhere. Solid terrain gets the same depth pre-pass (2026-12-16,
    `pack_world.rs`, `solid_prepass`), so its early-depth shading runs once
    per visible pixel: Complementary at 4K, terrain 0.03-0.06 ms less in
    four of four runs. A pack fading chunks out gets it for the near band
    only. The cutout pair
    needs no split: its depth pre-pass runs the
    program's own discards. At 4K with Complementary (`perf/
    user_settings_pack`), terrain went from 1.70/1.74 ms with the late test
    everywhere to 1.42/1.38 ms, 202.6/191.8 to 213.3/206.5 fps; early tests
    everywhere (the band back) measure 1.18/1.28 ms.
  - The full-screen `copy_depth_flipped` after the pack's final pass runs
    only on frames that draw something late that tests depth (chunk
    borders, world text, the world border: `late_pack_draws_need_depth`):
    195.9 to 202.6 fps, its 1% low 69.9 to 111.9.
  - Distant programs also get `dhProjection` as their `gbufferProjection`
    (and its inverse), as under Iris, so a pack's `ScreenToView` of
    `gl_FragCoord.z` in `dh_terrain` gives the real distance.
  - Test: `world/shaderpack_distant_seam` looks along the ground across the
    seam at render distance 4 and checks rows below it hold no sky
    (`ground_rows`, a harness check: at most 1% of pixels bluer than green).
  - Test: `world/shaderpack_distant`: a tower past render distance 2 must
    show with distant terrain on (`differ_screenshots` on the `on` and
    `off` shots).

- **Name tags and world text through the pack** (`world_text.rs` `draw_pack`, `PackGeometry::{TextSeeThrough, Text}`, `Geometry::Text` in `eternal-shaderpack`): name tags, sign text and text displays draw through `gbuffers_entities_translucent` (else `gbuffers_entities`) after translucents, as Iris draws vanilla's `TEXT` types, so they take the pack's fog and lighting. Each run of quads on one font page binds that page as the pack's one texture: a 2D view of one array layer, the grey pages read as white with their coverage for alpha (`create_layer_view`'s `intensity`). `entityId` is the pack's `name_tag` id from `entity.properties` on text and 0 elsewhere, as Iris sets it; Complementary brightens text and fades its background by that id. The normal points at the eye. The full-screen depth copy now runs only for text, items or lines the pack didn't draw.
