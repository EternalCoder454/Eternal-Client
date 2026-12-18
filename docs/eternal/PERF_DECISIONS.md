# Performance decisions: what was kept, what was dropped, and why

This file is for reviewers. It lists every performance idea from Eternal
Client's audits 5, 6 and 7 (2026-12-14 and 2026-12-15). For each one it gives:

- what was tried;
- the measurements;
- whether the code was kept;
- where the code of a dropped attempt can be read.

ETERNAL.md and the topic docs it lists describe the shipped features
(`changelog.md` has removed ones). This file covers the reasoning,
especially for ideas that are **not** in the code.

## How things were measured

- **Builds:** optimized `[profile.perf]` builds through
  `~/.cache/eternal-dev/helpers/perfbench.sh`. A base and a head binary are
  built from the same tree, with only the change toggled. Each scene runs at
  least twice.
- **Scenes:** `tests/ingame/perf/*.toml`, run headless at 1280x685. The
  `frame_times` report gives fps, 1% lows and per-pass GPU timestamps.
- **GPU-bound scenes:** `perf/eternal_gpu_heavy` (vanilla),
  `perf/eternal_gpu_heavy_classic` and `_vivid` (built-in shader), and
  `perf/eternal_gpu_heavy_pack` (Complementary Reimagined, a git-ignored
  fixture).
- **Pixels:** changes meant to be invisible are checked with
  `compare -metric AE` against a base-vs-base pair, because two runs of the
  same build differ slightly (time-driven clouds and foliage wind). Diff
  regions were inspected by eye.
- **Rule:** an idea is kept only if it measurably helps. Anything that changes
  pixels becomes an option, and the user decides its default.

The most important finding: **terrain is already cheap in this client.** In
the vanilla heavy scene, the terrain pass is 0.21-0.22 ms of about 0.47 ms of
GPU time. The existing GPU cull (frustum, cave-visibility graph, back-facing
face groups) leaves little to remove. The real costs are the built-in shader's
G-buffer, lighting and shadow passes, and shader packs. That is why most
terrain ideas below were dropped.

## Kept

| Item | Result | Where |
|---|---|---|
| Atlas UV resolved per vertex (audit 7 item 1) | Vanilla terrain 0.24 to 0.22 ms GPU, +5-10% fps; Eternal Classic native shadow 0.32 to 0.30 ms, about +2% fps. Vanilla pixels identical within noise. | `shaders/atlas_sprite.glsl` (`atlas_sprite_uv`, `sample_atlas`), `chunk.vert`, native G-buffer and shadow shaders; commit bac75ece |
| Shadow Updates, Smart by default (audit 7 item 7) | The built-in shader reuses its shadow map while nothing that casts shadows changed: shadow 0.30 to 0.01 ms, Eternal Classic 616 to 751 fps standing still. No stale shadows after block placement, time change or teleport. The map is never reused more than 2 blocks from where it was drawn. | `renderer/native_shader/shadow_cache.rs`; commits 5fac65fd, e70dcac8 |
| `LivingEntity` 3136 to 1168 bytes (audit 5) | Rare per-mob state boxed behind `entity::rare::Rare<T>`; equipment is a boxed slot array. | `entity/rare.rs`, test `living_entity_size` |
| Mesher snapshot as fixed arrays (audit 5) | 2-5% faster meshing where it moved (caves 1.16 to 1.13 ms, glass 1.90 to 1.80 ms); mesh hashes unchanged. | `renderer/chunk/mesher.rs` |
| Particle culling, Unfocused FPS (audit 6) | See [rendering.md](rendering.md) ("Particles and block effects", "Video options and frame pacing"). | `particle/cull.rs`, `ui/menu/unfocused_fps.rs` |
| Shader pack 4K batch (audit 10, 2026-12-15) | Complementary at 4K with the user's settings, two runs each, each change switched off alone with `ETERNAL_PERF_OFF`: all on 194.7 fps / 5.03 ms GPU, all off 181.1 fps / 5.38 ms (the session's starting point was 179.1 fps / 5.58 ms). Sky after opaque terrain: sky 0.19 to 0.06 ms. Cutout depth pre-pass then early-Z shading: terrain 1.67 to 1.54 ms. Extruded view-frustum shadow culling (the camera frustum's light-facing planes plus its silhouette edges pushed along the light, honouring `shadow.culling`): shadow terrain 0.60 to 0.53 ms. Narrow colortex formats as the pack asks: no measurable time here, kept for the VRAM. Screenshots on vs off differ less than two identical runs do (the pack's sky and water move). | `eternal-terrain/shaders/cull.comp`, `chunk/buffer.rs` (`extruded_view_planes`), `pipelines/shaderpack.rs` (`buffer_format`, the cutout pair), `renderer/mod.rs` (late sky) |

## Dropped, with reasons

Each diff in `docs/eternal/reverted/` applies against the commit named for its
item.

### Audit 9 (2026-12-15, shader packs at 4K)

The built-in shader (Eternal Classic, Vivid) was removed on 2026-12-15 at the
user's request, so the audits below that measure it are history. Shader packs
are now the only shader path, and the user's target is Iris: 240-250 fps with
Complementary Reimagined at 4K on their 7900 XTX.

**Measured at 4K** (`RES=3840x2160 perfbench.sh run`, headless gamescope;
`perf/user_settings_vanilla` and `_pack`, the user's settings: render distance
16, no distant terrain, 100% scale, unlimited fps):

- Vanilla: 2,880-3,150 fps, GPU 0.27-0.29 ms (terrain 0.16-0.19 ms).
- Complementary Reimagined: 155-180 fps, GPU 5.6-6.0 ms: composite 2.0-2.1,
  gbuffers 1.85-1.90, shadow 0.77-0.79, deferred 0.48, water 0.25-0.55,
  hand 0.14.

**Step 1: optimizing compiler instead of naga.** Dropped: no gain.
- *Idea:* naga writes SPIR-V with almost no optimisation, while Iris hands the
  GLSL to the GL driver's optimizing compiler.
- *Tried:* the translated pack GLSL dumped, compiled offline with glslang and
  spirv-opt (shaderc, `OptimizationLevel::Performance`, Vulkan 1.2; all 38
  compiled), and loaded instead of naga's output.
- *Result:* naga 1.89/1.88 gbuffers, 2.07/2.05 composite; optimized
  1.90/1.96 gbuffers, 2.22/2.20 composite. RADV's own compiler (ACO) does the
  optimising; the front end's SPIR-V doesn't matter.
- *Code:* `reverted/a9_pack_glslang_spirv_opt.diff` (env-gated dump and load
  in `shaderpack/glsl/compile.rs`); the offline tool was
  `~/.cache/eternal-dev/helpers/spvopt`.

**Per-pass timing** (`ETERNAL_PACK_STAMPS=1`, kept: a GPU stamp after every
pack geometry pass and full-screen program; 64 stamps a frame instead of 24).
Complementary at 4K: terrain 1.62-1.65, shadow terrain 0.67, sky basic 0.20,
water 0.24-0.54, deferred 0.47, composites 0.30/0.63/0.29/0.12/0.37/0.36.
Iris's 240 fps is 4.2 ms a frame; with the pack's own deferred and composite
maths (about 2.5 ms) in both, the gap is in terrain, shadow and sky.

**Step 2: early depth tests for solid pack terrain.** Kept.
- *Why:* the pack's `gbuffers_terrain` discards for its alpha test, which
  turns the GPU's early depth test off, so every solid fragment was shaded
  before being found hidden.
- *Change:* `shaderpack/early_z.rs` adds `OpExecutionMode EarlyFragmentTests`
  to a copy of the program's SPIR-V (refused for shaders writing
  `gl_FragDepth`); solid terrain draws through that pipeline variant, cutout
  through the pack's own. Solid blocks have alpha reference 0, so the discard
  never fires for them.
- *Result:* terrain 1.62/1.65 to 1.43/1.44 ms, GPU 5.65/6.00 to 5.48/5.80 ms.
  Pixels: 88-90k differing pixels against 141-153k between two base runs.
- *Shadow pass:* the same variant there made shadow terrain 0.67 to 0.87 ms,
  so it isn't used there.

**Step 3: near-to-far draw order, again, now with early-Z.** Dropped: no gain.
- *Why retry:* audit 7 item 2 measured it while pack terrain had no early
  depth test (its alpha-test discard), so order couldn't matter then. With
  step 2's early-Z, nearer sections first might reject more hidden fragments.
- *Tried:* audit 7's change (4 distance buckets per arena, drawn bucket by
  bucket across arenas), reapplied on the step 2 tree.
- *Result (two runs each, views a and b):* terrain 1.41/1.49 and 1.40/1.43 ms
  base vs 1.41/1.44 and 1.43/1.46 ms head; shadow terrain, sky and water
  unchanged; GPU 5.45/5.84 and 5.44/5.77 vs 5.47/5.79 and 5.51/5.83 ms. All
  noise: the remaining terrain cost is the pack's shading of visible
  fragments, not overdraw.
- *Code:* `reverted/a9_cull_order_early_z.diff` (base 402f9b6a).

**Ethereal (compatibility, 2026-12-15):** its water, deferred and composite
passes failed naga validation; the translator now drops function prototypes
(commit 402f9b6a). Not a speed change.

**Step 4: one terrain vertex for vanilla and packs.** Kept.
- *Why:* every pack toggle or switch remeshed the world (packs had their own
  24-byte vertex carrying `mc_Entity`), and the user wants settings to apply
  at once.
- *Change:* a 20-byte vertex for both (vanilla's was 16); `mc_Entity` comes
  from a per-state GPU table, shades stay apart and vanilla multiplies them.
- *Cost (4K, `perf/eternal_gpu_heavy`, two runs each):* terrain 0.54-0.57 to
  0.55-0.60 ms; view a 589-594 to 582-583 fps, views b and c within noise.
  Chunk memory +25% without a pack, -17% with one.
- *Gain:* no remesh on toggle (`world/shaderpack_toggle`, `terrain = "kept"`).

**Step 5: Iris's buffer settings, mipmaps, shadow distances and view culling.**
Kept. See [shaderpacks.md](shaderpacks.md) ("Iris's buffer sizes, scales,
mipmaps and shadow distances"). GPU at 4K, Complementary: 5.47/5.83 ms before step 5, 4.75/5.04
ms after (about 176 to 193 fps; fps swing with the desktop's GPU use).

**Step 6: pack atlas without anisotropic filtering.** Dropped: no gain.
- *Idea:* Iris samples the atlas without our Anisotropic Filtering, and
  Complementary reads the atlas many times per pixel.
- *Result (`perf/user_settings_pack_af4`, 4x, A/B in one build):* terrain
  1.41-1.47 ms with it, 1.46-1.49 ms without. RADV's anisotropy is nearly
  free here.

### Audit 8, piece A (2026-12-15, built-in shader speed-ups)

Base 9fe00e21. Two runs each of `perf/eternal_gpu_heavy_classic` and `_vivid`
(views a, b, c), base vs head, GPU stamps in ms. fps was bimodal between runs
of the SAME binary (300 or 700 fps, in both base and head), so it is not used.

**Kept (items 1 and 2, measured together):**

| Stamp | Base (4 runs) | Head (4 runs) |
|---|---|---|
| native water, view c (stacked glass) | 1.79, 1.86, 1.81, 1.82 | 1.63, 1.63, 1.63, 1.68 (about -9%) |
| native deferred, views a/b | 0.06-0.07 | 0.05-0.06 (about -10%) |
| native gbuffer | 0.62-0.76 | 0.61-0.75 (noise) |

Pixels: `world/eternal_native_core` and `_look` shots, `compare -metric AE`,
base vs head is inside the base-vs-base noise (for example classic_blocks
7106 vs 24454 differing pixels, vivid_blocks_lit 0 vs 1101).

- Shadow gating: `native_deferred.frag` skips `native_shadow` when the sky
  light is at or under 0.30 (the gate in `native_light` is exactly 0 there) or
  the face is turned from the light and the class is not foliage, metal, glass
  or ice (the only classes that use the shadow with no cosine factor).
  `native_water.frag` skips it at sky light at or under 0.25 (every use is
  scaled by `smoothstep(0.25, 0.9, sky)`, and native_light's own gate is 0).
- `native_shadow_sample.glsl`: texel and side from the frame uniform instead of
  `textureSize` and matrix reads; a constant Vogel table rotated once per
  pixel instead of `sqrt`, `cos`, `sin` per tap.
- G-buffer terrain: the muted biome tint is computed per vertex (linear in
  the tint, so identical), the unused `v_rel` input is gone, and the
  `flags` byte (never read by any pass) is no longer written. The tint is a
  new `v_tint_muted` output at location 1 of `native_gbuf_terrain.vert`
  (water still reads the raw `v_tint`).
- `layout(early_fragment_tests)` on the solid G-buffer shader (no discard, no
  depth write). No measurable effect, drivers already do it; kept as it is free.

The per-item share was not separated (one build); the gains show in the water
and deferred stamps, which is where the shadow gating applies.

**Dropped: item 3, G-buffer shrink.** Only the terrain G-buffer shader writes
the normal target (entities and distant terrain draw after the deferred pass
into the HDR image), and its normals are only cardinal, so a face index plus
class in an `Rg8Unorm` target is exact (14 to 8 bytes per pixel). Built and
run: native gbuffer 0.72/0.62/0.76 base vs 0.72/0.63/0.71 head, deferred
unchanged, so within noise; reverted. Diff:
`docs/eternal/reverted/a8_gbuffer_shrink.diff` (apply on 9fe00e21 plus the
kept items above). It would still save about 6 bytes per pixel of VRAM if that
ever matters. The final tree was not rebuilt after the revert.

### Audit 7 (2026-12-14/15, big-multiplier ideas)

- **Item 2: front-to-back draw order after the GPU cull.** Dropped: no gain.
  - *Idea:* `cull.comp` appends draws with an atomic counter, which loses the
    CPU's near-to-far sort, so early-Z might reject less overdraw.
  - *Tried:* each arena's sections split into 4 distance buckets, drawn bucket
    by bucket across arenas.
  - *Result:* the terrain stamp moved 0.24 to 0.23 / 0.21 ms, the native
    G-buffer 0.72 to 0.73 ms and the pack G-buffers 1.40 to 1.38 ms, all
    within noise. Overdraw is not what these passes wait on.
  - *Code:* `reverted/cull_order.diff` (base 3084cb5f).
- **Item 3: shader-pack shadow culling.** Dropped: changes nothing for real
  packs.
  - *Tried:* honouring `shadowDistanceRenderMul` and `entityShadowDistanceMul`
    from `shaders.properties` (Iris semantics), and frustum-culling shadow
    block entities.
  - *Result:* Complementary Reimagined sets `shadowDistance` 192 and neither
    multiplier, so the distance part does nothing for it. The pack shadow
    stamp was identical (0.78 ms and 0.64 ms, base and head); pixel diffs were
    within noise.
  - *Worth re-applying* if a pack that does set `shadowDistanceRenderMul`
    matters. The TODO in `renderer/mod.rs` still marks the spot.
  - *Code:* `reverted/shadow_cull.diff` (base 3084cb5f).
- **Item 4: Hi-Z occlusion culling.** Measured, never built.
  - *Reason:* the terrain pass is 0.21-0.22 ms, under the 0.3 ms bar where a
    depth pyramid and a second cull phase could pay for themselves.
  - *Design note, if reopened:*
    - add a phase uniform and a visible-last-frame bit in `cull.comp`'s
      section meta;
    - phase 1 draws last frame's visible set;
    - `hiz_reduce.comp` builds a max pyramid;
    - phase 2 tests the remaining boxes;
    - boxes crossing the near plane or the screen edge count as visible;
    - shadow views keep today's cull.
- **Item 5: greedy meshing.** Measured, never built.
  - *Measured:* a counting pass over the mesher's real output. Strict equality
    (all corners' light, AO and tint, and UV orientation) removes only 24% of
    quads (caves 6%, ocean 63%). The rest is blocked by AO/light/tint
    differences (about 24 points) and by random block rotation on grass,
    stone, sand and others (about 24 points).
  - *Cost and benefit:* the saving is about 20 MB of vertex memory at render
    distance 32 (about 1.4% of peak VRAM) and no GPU time. Building it would
    take 2-3 days: a merge pass, a per-vertex tile count (the 16-byte vertex
    has no spare bits) and `fract()` tiling after the per-vertex atlas resolve
    from item 1.
- **Item 6: distant terrain AO.** Dropped: AO is a small part of the distant
  pass.
  - *Part A, cheaper maths:* a rotated constant Vogel disc instead of per-sample
    trig, and one scalar for position reconstruction. Pixels matched, but GPU
    time was identical: the pass is bound by its about 20 depth fetches per
    pixel, not by arithmetic. Code: `reverted/distant_ao.diff`.
  - *Part B, a High/Low/Off option:* with distant terrain filling the view,
    Off saved only 0.04-0.05 ms and Low 0.01-0.02 ms. The 0.20 ms `distant`
    stamp is mostly the terrain draw. Not worth a setting. Code:
    `reverted/distant_ao_option.diff` (base 5fac65fd; this diff also contains
    a few unrelated Shadow Updates hunks in shared option files, which are
    already in the tree).
- **Item 8: entity animation LOD.** Measured, never built.
  - *Measured:* posing every entity in the busy lobby scene costs about
    0.055 ms per frame. No perf scene poses anything beyond 32 blocks;
    `terrain_and_entities` spends about 0.002 ms per frame on far entities.
  - *Reason:* nothing for an LOD to save.

### Audit 8 (2026-12-15)

- **GPU vendor profile (G1, G5, G7 kept in part; G2 deferred).** Built
  `rhi/vulkan/gpu_profile.rs`, logged as `GPU profile: ...` and shown in
  F3's GPU card (`AMD · SAM · Anti-Lag`).
  - **Small BAR (G1, kept):** a discrete GPU whose device-local,
    host-visible heap is 512 MB or less (NVIDIA without Resizable BAR) puts
    `CpuToGpu` allocations of 4 MB and up (chunk staging) in host memory
    that isn't device-local (`Allocator::set_large_host_outside_bar` in the
    allocator fork), so the 256 MB window stays for the small per-frame
    buffers. Not measurable here (this RX 7900 XTX has SAM:
    `ReBAR/SAM 24560 MB`); `ETERNAL_FORCE_SMALL_BAR=1` takes the path on
    any GPU. iGPU staging bypass not built: unified memory already lands
    in host-visible device memory through the same preference.
  - **Reflex / Anti-Lag (G5, kept, off where absent):**
    `VK_NV_low_latency2` (sleep on a timeline semaphore with a 50 ms bound,
    markers around submit and present) or `VK_AMD_anti_lag` (input and
    present stages). Both only when the driver lists them;
    `ETERNAL_LOW_LATENCY=0` turns them off, `ETERNAL_GPU_PROFILE=generic`
    every vendor path. This machine's RADV listed neither in the headless
    runs (`no low-latency`), so neither path has run here yet: Reflex needs
    an NVIDIA card to test.
  - **Alignment (G7): no change needed.** Every uniform and storage buffer
    descriptor binds at offset 0, so NVIDIA's 256-byte offset alignment
    never applies.
  - **Transfer queue (G2): deferred.** Detected and reported, not used:
    moving uploads to NVIDIA's copy engine needs queue-family ownership
    transfers and a second submit path, and can't be tested on this AMD
    card.

- **Shader-pack renderer, piece B (all three items dropped).** Measured with
  `[profile.perf]` builds of 9fe00e21 (base) and the tree with all three items
  (head), `perf/eternal_gpu_heavy_pack` views a/b/c and
  `perf/eternal_shadow_pack`, Complementary Reimagined. GPU stamps (ms),
  base run 1 / base run 2 / head run 1:
  - view a: shadow 0.78/0.78/0.80, gbuffers 1.42/1.38/1.41, composite 0.46/0.45/0.47
  - view b: gbuffers 1.30/1.28/1.29, water 0.45/0.45/0.45
  - view c (glass): gbuffers 0.64/0.65/0.62, water 9.39/9.36/9.35
  - shadow_pack: shadow 0.64/0.65/0.65, gbuffers 0.49/0.48/0.50, composite 0.23/0.23/0.23
  - Whole-frame `gpu` 3.16/3.11/3.17 ms (a). fps was useless here: other
    helpers' runs shared the machine, and base fps itself ranged 200-311.
  - Head is inside base-vs-base noise everywhere. Pixel diffs were not run,
    because nothing was worth keeping. A second head run was cancelled.
  - *1. Solid terrain loses early-Z.* The review is right that
    `AlphaTest::TERRAIN_LAYER` puts a runtime `discard` in the solid layer. I
    compiled a separate solid fragment shader (no test) as the program's
    `variant` pipeline, with `layout(early_fragment_tests) in;` when the pack
    body has no `discard`/`gl_FragDepth` (naga emits it; unit-tested). But
    Complementary's own `gbuffers_terrain` fragment has `discard`s of its
    own, so early-Z cannot be restored for it; only our extra test is gone,
    and the GPU stamps did not move. A pack's `alphaTest.<program>` override
    still wins (no variant is built). Worth revisiting only for a pack
    without its own discards.
  - *2. Matrices per invocation.* Added `view_inverse`, `projection_inverse`,
    `view_projection` and the normal matrix to `FrameUniform`, with
    `pomme_matrices_frame()` for terrain/water vertex and every geometry
    fragment, and constants for full-screen passes. Per-instance model-views
    (entities, block entities, sky, particles) keep the per-invocation path.
    No change: Complementary reads `gbufferModelView*` uniforms, not the
    built-in matrices, so the inverses were already dead code that the driver
    drops.
  - *3. Double clears.* `copy_opaque_depth` does rewrite both opaque depths
    in full before `deferred`, so they were skipped unless the pack has a
    `prepare` pass (which reads them earlier; Complementary has none). Colortex
    clears cut to the side gbuffers draw into (`current`), as a full-screen
    pass writes the other side whole. No change in any stamp (the clears are
    a few texture fills).
  - Code, all three items: `reverted/shaderpack_pack_perf_audit8.diff`
    (base 9fe00e21; the first block is a summary of the `terrain` closure
    change in `renderer/mod.rs`, the rest is a real patch).

- **Round 2 (V1, V2, V4/8, V6, G6, native water): only V6 kept.** `[profile.perf]`
  builds of 11e58f8d (base) and the tree with every item (head), two passes
  each, alternating base and head on an otherwise quiet machine (the first pass
  shared the CPU with a compile and is not used). Pass 2, base / head:
  - `perf/eternal_gpu_heavy_classic` views a/b/c: gbuffer 0.73/0.72,
    0.63/0.63, 0.10/0.10 ms; distant 0.23/0.23, 0.24/0.24, 0.13/0.13; water
    0.10/0.09, 0.17/0.16, 1.67/1.67; fps 730/738, 746/751, 460/462.
  - `perf/eternal_gpu_heavy`: gpu 0.48/0.48, 0.52/0.52, 0.37/0.37 ms.
  - `perf/eternal_lobby_heavy`: 923/893 fps (pass 1: 912/893), encode 0.62/0.62.
  - `perf/entity_features_mobs`: 2579/2538, 1543/1516, 2032/1995 fps.
  - `perf/eternal_particles`: mixed in both passes (2947/3166, 2349/2174, ...).
  - `perf/eternal_grow_distance` view c: 4248/7796 fps (pass 1: 4746/5670); the
    other views are flat.
  - *V6, kept:* the GPU cull's count readback runs only with F3 open (and in the
    test harness, unless `ETERNAL_NO_CULL_STATS`); water re-sorts only when a
    translucent segment changed (`water_dirty`), reusing its scratch Vecs.
  - *V4/8, distant mip-0 gate, dropped:* the second `textureLod` only for
    cut-out or fading texels. Distant stamps identical.
    `reverted/a8r2_distant_mip_gate.diff`.
  - *G6, no fragment stage on depth-only pipelines, dropped:* the solid
    shadow caster and the distant chunk-bounds pipeline. The shadow stamp is
    0.01 ms with Smart updates and the driver already skips an empty fragment
    shader. `reverted/a8r2_g6_no_fragment.diff`.
  - *V1, entity frustum test before the ray culler and one cursor for all nine
    rays, dropped:* 2-3% fewer fps in the lobby in both passes, the
    mob-heavy scene 1-2% lower. `reverted/a8r2_v1_entity_cull.diff`.
  - *V2 (cheap part), particle scratch reuse, dropped:* no consistent change;
    instanced billboards not built (particles cost 0.1-0.4 ms of encode at
    thousands of fps). `reverted/a8r2_v2_particles.diff`.
  - *Native water: skip the wave noise past 110 blocks, dropped:* exact (the
    wave strength is already 0 there), but the glass/water view's water stamp
    stayed 1.67 ms: its water is near. `reverted/a8r2_water_noise_skip.diff`.
- **Round 2, not built (cost already below the noise):**
  - *9, `LoadOp::DontCare`:* post 0.00 ms, bloom 0.05 ms; RDNA3 clears fast and
    only tiled mobile GPUs gain from it.
  - *V5, HUD icon key Strings:* a few dozen short allocations a frame, a few
    microseconds.
  - *V7, shadow caster pre-filter:* `extract_shadow` already returns at its
    first line for anything 16 blocks away.
  - *10, stack arrays in Vulkan recording:* a handful of small Vecs a frame.
  - *6, shader-pack CPU encode:* the per-frame uniform map is ~100 inserts;
    pack scenes are GPU-bound (encode 0.45-0.7 ms against 1.2-4 ms GPU wait).
  - *3, native misc:* shadow 0.01 ms and bloom 0.05 ms leave nothing to win
    from a solid-only shadow vertex shader or R11G11B10 bloom; the Smart
    shadow's wind redraw follows the 20 Hz tick clock, rarer than Half Rate's.
  - *V3, name tags:* skipped before formatting for an entity off screen
    (`app/phases/nameplate_cull.rs`), as vanilla only extracts names for
    entities that pass `shouldRender`. Benchmarks draw no names, so it isn't
    measured; kept for parity.

### Audit 6 (2026-12-14)

- **Ambient animate-tick lookups:** skipping sections without such blocks (about
  1300 lookups a tick). No measurable gain. Code: `reverted/ambient_ticks.diff`.
- **Dropped without code worth keeping:**
  - *Skipping the shader-pack opaque-depth copy:* Complementary reads
    `depthtex1`, so nothing was skipped.
  - *`Discard` stores on pack depth:* every pack depth is read later.
  - *Sky after terrain, 4-vertex entity shadows, a shared camera uniform:* 18
    writes of about 1 KB, under 0.02 ms.
  - *Uploading only visible animated sprites:* uploads already read 0.00 ms.
  - *Network scratch buffers:* inbound packets already allocate once.
- *Note:* the perf scenes were CPU-bound at the time, which is why GPU-heavy
  scenes were added for audit 7.

### Audit 5 (2026-12-14)

- **Frame pacing:** advancing the limiter's `last_frame` to the target time,
  plus a 50 us `PR_SET_TIMERSLACK`. Linux's default slack is already 50 us, and
  `perf/eternal_capped_144` read 144.0 fps either way, with 1% lows 97.3
  against 95.5. No gain. Windows needs nothing: std's `sleep` uses a
  high-resolution timer.
- **Chunk packets on tick frames ("packet lanes"):** holding chunk and block
  packets in an ordered queue once the 3 ms chunk budget is spent, even on
  frames that owe a tick. An A/B of the same build showed no consistent gain
  (`perf/eternal_grow_distance` worst frames 38.6/16.4 ms on against
  14.3/17.1 ms off). It also risks packet-order bugs. Code:
  `reverted/packet_lanes.diff` and `reverted/packet_lanes.rs.txt`.
- **Direct palette conversion for the distant-terrain preview:** tested equal
  to the wire round trip, but measured 14 us a section against 1-4 us for the
  round trip (the server's writer packs whole words). Not kept.
- **`MAX_FRAMES_IN_FLIGHT` 3 to 2:** `perf/eternal_shadow_pack` 1% low fell from
  260 to 210-229 fps; the lobby was flat. Stays at 3.
- **`target-cpu=native`:** no gain, and glass meshing about 20% slower. Opt-in
  only (`ETERNAL_NATIVE=1`).
- **PGO:** meshing 15-20% faster but no clear fps change. Opt-in only
  (`just pgo`).

### Lazy block and item model building (not built, 2026-12-16)

The architecture review proposed baking block and item models on first
sight instead of at startup. Measured in the user's own launch logs (four
launches, 2026-12-16): the whole start, from the installation line to the
chunk arenas, takes about 0.4 s; block models bake in 31-32 ms (1,217
blocks) and item models in 9-10 ms (931 models). Lazy baking could save at
most about 40 ms once, and would move that cost into the first frames that
meet each block (meshing would wait on a bake), so it was not built.
Memory, measured again 2026-12-16 on the owner's request: the baked quads
are about 10 MB (86,376 block-model quads in 8,596 models, 9,212 item-model
quads, 108 bytes each). Baking lazily needs the model and blockstate JSON
kept (3.2 MB) and a lock around the model loader for the mesher threads,
and a world meshes most common blocks early, so the saving would be a few
MB. Still not built; shrinking `BakedQuad` would save more. The
30-second gap before "Atlas built" in harness logs is the test runner's own
wait, not the client.

## Vulkan 1.3 dynamic rendering and bindless textures (2026-12-16)

Measured, not built. A CPU profile of the busiest scene
(`perf/eternal_lobby_heavy`, 128 armoured NPCs, armour stands, holograms,
860 fps), 435 busy main-thread samples with `eu-stack` (HANDOFF.md, CPU
profiling): 39 (9%) are in the RADV driver at all. Of those, binding
pipelines and drawing 11, descriptor sets 4, submit and fence waits 7.
Render pass objects cost one sample: `begin_render_pass` is two cache
lookups. Dynamic rendering would remove the render pass and framebuffer
caches but not these calls; bindless would remove at most the 4 descriptor
samples (about 1%). Both mean recreating every pipeline. Not worth it while
the CPU frame is spent in our own code.

Done instead from the same profile: 29 samples (7%) were SipHash lookups in
maps keyed by our own data (item meshes by name, the held-item memo,
equipment layers, entity culling, block entities by chunk, the rig cache);
those maps use `foldhash` now, 861 to 890 fps in the same scene.

## Busy-hub CPU, second pass (2026-12-16)

Measured, nothing built. 245 main-thread samples of the same hub with
source lines (`eu-stack -s` on the `perf` build, which has line tables):
world text (name tags, holograms) is about 20%, of which 6% is the
upload itself (`render_frame.rs` `world_text_pipeline.prepare`, already
written straight into the mapped buffer, so only fewer bytes would help)
and the rest glyph quads; mob poses about 14%, computed once per mob and
reused by armour, held items and the draw. What's left is spread over
uploads, the entity list and matrix maths, with no single place worth a
change. Next idea if needed: build each name tag's glyph quads once in
tag space and only move them per frame, which also needs the shader pack
text path changed.

## RAM: the research list, checked against the code (2026-12-16)

A list of six RAM causes from another tool, each checked first. Measured
with `perf/zz_ram_pack_cycle`-style runs (RSS each second while
MineTanki's server pack loads, then is removed), the `perf` build:

- Atlas copies kept after upload: not so. `TextureAtlas::upload` consumes
  the CPU atlas, its PBR images and the staging buffers. Only distant
  terrain's per-sprite pixels stayed, at full size; they are now kept at
  16x16, the size distant terrain bakes at (unit test: same texels). No
  saving with 16x packs; a 512x pack's thousand sprites drop from about
  1 GB to 1 MB. Not measured in-game (no HD pack fixture).
- Font sheets kept decoded: so. MineTanki's 86 bitmap sheets were 97 MiB
  decoded. Sheets over 256 KiB now keep their file and decode when a glyph
  is first drawn (32 MiB cache). With the pack loaded 1,593 -> 1,497 MiB,
  peak 1,810 -> 1,690.
- mimalloc never purging: not so. `lib.rs` already sets
  `mi_option_purge_delay` to 10 ms. Dropped: an idle `mi_collect(true)`
  after leaving a world or a pack swap. After the pack was removed RSS was
  412 MiB without it and 424 with it (noise).
- 64 MiB minimum host memory blocks: dropped. 16 MiB showed no change in
  the same runs. Diff: `reverted/ram-mi-collect-host-blocks.diff`.
- Unbounded player skins: not so. `MAX_PLAYER_SKINS` is 128 and skins
  are cleared when leaving a server.
- Server packs held in RAM: not so (zips stream from disk).

## Joining and switching servers: a second list, checked (2026-12-16)

Another research list, each claim checked against the code first.

- Cached server packs hashed on every join: so (vanilla does it too). A
  pack's size and modification time are now stored beside it once its
  hash checks out (`<sha1>.verified`); an unchanged file is trusted
  without reading it. The hash itself moved from `sha1_smol` to `sha1`,
  which uses the CPU's SHA instructions: 160 -> 66 ms for 200 MB.
- The same pack reloaded on a proxy's lobby switch: so. A push whose id
  and SHA-1 match the pack already loaded now answers Accepted, Downloaded
  and SuccessfullyLoaded at once, with no download or reload.
- Language files and the sound index on the main thread during a swap:
  not so. The swap's time is GPU uploads (the atlas, entity textures, menu
  images); language and sounds take about 2 ms of a 218 ms swap.
- Skipping block re-baking when a pack only changes fonts, GUI or items:
  not built. The bake already runs on a worker; the main-thread cost is
  the uploads, which a GUI-only pack still needs.
- A bigger chunk budget right after joining (25 ms a tick for the first
  49 batches, against vanilla's 7): dropped. Time until 780 columns were
  loaded and meshed at view distance 16, three joins each: 5.97 s
  without, 5.92 s with (noise); the server's generation sets the pace.
  Mesh uploads were already capped per frame by the staging buffer.
  Diff: `reverted/join-chunk-budget.diff`. The harness check used,
  `terrain = "columns:N"`, stays.
- Known-pack registry NBT converted on every join: so, but it costs about
  2 ms per join (every registry, release build), not 150-400 ms. Not
  cached.
- Mojang session TLS warm-up: already done. `session::warm` opens the
  connection when a join starts and the join reuses it from the pool.
- Shedding decorative ticks under load: not built. Particles already tick
  on worker threads, and in the 128-NPC hub sample ticking was about 1%
  of the main thread (3 of 245 samples).

## A third list: ten ideas, checked (2026-12-16)

- Disk cache for shader pack SPIR-V: not built. The programs compiled one
  after another on one worker; they now compile on every core (rayon).
  Complementary in-game: 1,440 -> 230 ms (two runs each, optimized build,
  `RAYON_NUM_THREADS=1` for the before). A cache could only save the
  remaining ~0.2 s.
- A dedicated transfer queue: not built. Uploads cost CPU copying into
  mapped memory (`write_at`), not GPU queue time: the frame reports show
  uploads at 0.00 ms of GPU time and no GPU wait.
- zlib-rs for packets: already used (`flate2` with `zlib-rs`).
- Recovering from a lost GPU device: not built. It means rebuilding every
  GPU resource mid-game, and the only way to test it is to hang the GPU,
  which on amdgpu resets the whole desktop.
- Late-latched mouse look: not so. winit delivers input between frames, so
  no newer mouse movement exists while a frame is built; reading it later
  in the frame gets the same value.
- A disk cache for baked models: not built. Baking block and item models
  takes about 45 ms at startup (1,313 blocks, 931 items).
- Auto-reconnect: already there (the Disconnected screen counts down, with
  Cancel). Server pre-ping: built (see `online.md`).
- Per-server presets: built (see `online.md`).
- GPU pass and memory breakdown: built as two F3 cards (see `ui.md`).
- Streaming big custom sounds: already so. Sounds marked `stream` stream,
  and every sound decodes on the sound engine's own thread, never the
  render thread.

## Several windows and AI agents: a list, checked (2026-12-16)

Built: see `development.md`, "Several clients and AI agents". Not built:

- Background throttling: already there. A minimized or hidden window
  draws 10 fps (vanilla), and Settings > Unfocused FPS caps a window
  without focus at 15, 30 or 60.
- `--no-pipeline-cache-write`: not needed once each process writes its own
  temporary file and renames it whole.
- `--low-vram` and `--render-distance`: `--profile` gives a window its own
  settings instead.
- The control socket in release builds: it stays in test-harness builds.
  A port that can type chat and click for the player shouldn't ship to
  every player, and agents already have the harness build.
- A tick-only bot mode with no GPU, and an offscreen mode rendering only
  for screenshots: the game loop runs from the window and renderer, so
  either is a large restructuring of the app, not a flag.

## Vulkan 1.3 dynamic rendering and bindless: measured, not built (2026-12-16)

What they remove is CPU work recording a frame: render pass and framebuffer
cache lookups, and descriptor set binds. Stack samples of the busy-hub scene
(`perf/eternal_lobby_heavy`, CPU-bound at about 860 fps; `eu-stack`, 263 to
443 samples a run across all threads, three runs) show render pass setup in
1-2 samples (under 0.5%) and descriptor work in 0-3 (under 1%). With a
shader pack at 4K the GPU is the limit (Complementary: 4.6 ms of GPU work a
frame, no CPU wait), so neither can raise fps there. Not worth a backend
rewrite.

## A shader pack list (Gemini), checked at 4K (2026-12-16)

Complementary Reimagined, `perf/user_settings_pack`, 3840x2160 headless,
`ETERNAL_PACK_STAMPS=1`, two views. Base: 4.56-4.80 ms GPU, 196-213 fps
(terrain 1.37-1.52, shadow terrain 0.22-0.40, Deferred 0.46, Composite #1
0.65, water 0.30/0.62, Composites #4/#5 0.37/0.35).

- Shadow face culling by the light: already in `cull.comp` (solid faces
  turned from the light are skipped; cutout draws all, as light passes
  through it).
- Name tags through `gbuffers_entities_translucent`: already (7be24711);
  the 4K depth copy runs only for what still draws late.
- `at_midBlock` loop off: no change in any stamp. Complementary reads it
  only with colored lighting on; otherwise the driver drops it.
- Opaque depth copies (`depthtex1`, `shadowtex1`) off: the copy is 0.04 ms,
  and Complementary samples both (Composite #1 went 0.65 -> 0.85 ms reading
  garbage). Could save 0.04 ms only for a pack that reads neither.
- Full-screen targets cleared instead of loaded (as `DONT_CARE` would):
  no change in any stamp. RDNA3 doesn't load tiles.
- Narrower barriers: already one image barrier per texture with its exact
  stages.
- Hi-Z occlusion: not built. Terrain is 0.51 ms at 1080p and 1.39 at 4K,
  so about 0.22 ms is geometry and the rest per-pixel shading; occlusion
  culling only removes hidden geometry, at most part of the 0.22 ms
  (about 2%), and the draw lists are already sorted front to back.
- Kept instead: a depth pre-pass for solid terrain (see `shaderpacks.md`):
  terrain 0.03-0.06 ms less in all four alternating runs.

The rest of the frame is Complementary's own per-pixel maths (deferred and
composites, about 2.4 ms at 4K), which Iris runs too.
Code of the switches: `reverted/pack-midblock-depthcopy-fsload-switches.diff`.

## Anti-Lag capped high frame rates; Gemini's CPU list (2026-12-17)

The owner saw 866 fps in singleplayer against vanilla 26.4's 2,228 with
the GPU at 0.13 ms. `frame_times` now splits the CPU side (`cpu: update ..
(acquire, present, net), outside ..`), and that showed the frame's own work
at 0.07-0.08 ms with ~0.7 ms *outside* it. The cause was AMD Anti-Lag: a
newer Mesa now lists `VK_AMD_anti_lag` (it didn't when audit 8 added the
path), so it had quietly been running every frame, and its wait was the
biggest cost of a fast frame.

| Scene (RADV, 7900 XTX) | Anti-Lag on | off |
|---|---|---|
| busy hub (`perf/eternal_lobby_heavy`) | 663 fps | 834 fps |
| singleplayer (`perf/eternal_singleplayer`) | 1,318 fps | 2,180 fps |
| Complementary, 150% scale (`perf/eternal_gpu_heavy_pack`, 3 views) | 441 / 436 / 206 fps | 429 / 427 / 201 fps |

Changed: Anti-Lag is now opt-in (`ETERNAL_LOW_LATENCY=1`). A gate that ran
it only while frames took 4 ms or more was tried first and worked in the
busy hub (871 fps) and the first two pack views, but it couldn't be judged
on slow frames (the third view's GPU was shared with another game running
at the time), and Mesa's layer crashes in `vkQueuePresentKHR` when a frame
skips its calls, so a gate has to keep sending them with mode Off. For a
best case of +2.5% here that isn't worth the risk; opt-in is simpler.
Reflex (NVIDIA) is unchanged: it can't be measured here.

Gemini's list of per-frame CPU work, checked against the code and these
timings (no samply: `perf_event_paranoid` is 2 after the reboot):

- **One shared camera buffer instead of 17 `update_camera` calls:** each is
  a small memcpy into mapped memory, microseconds in total. Not built.
- **`mobs` HashMap per entity, `vis` allocated per frame:** the map is
  already the fast hash; instance and transform buffers are already reused
  (`scratch_instances`, `transform_pool`). `vis` borrows the mob table, so
  keeping it across frames needs unsafe lifetimes for a few hundred bytes.
  Not built.
- **Name tag glyph `Vec`s per tag:** they are allocated once per call, not
  per tag, and each glyph is looked up once already (audit 8). A layout
  cache keyed on the text is the remaining idea; it waits for a profile of
  the busy hub, where the frame is now 1.2 ms of entity and text work.
- **Weather columns, entity extras, GUI icon atlas, overlapping CPU work
  with the fence wait:** the fence wait is 0.00 ms in every CPU-bound scene
  above, so there is nothing to overlap; the rest wait for a profile too.

## Busy hub, profiled with samply (2026-12-17)

After Anti-Lag, `perf/eternal_lobby_heavy` (256 name tags, 128 armoured
NPCs, 64 minion stands) ran ~857 fps. samply on the main thread (needs
`perf_event_paranoid` at -1: at 1 the 516 KB lock limit stops it; the
kernel can also lower `perf_event_max_sample_rate`, so `samply-client.sh`
samples at 1 kHz) showed 18.6% in `memcpy` and 4.7% in `memcmp`.

| Change | Busy hub | Kept |
|---|---|---|
| Text vertices in cached system memory (`MemoryLocation::HostStream`) instead of VRAM written across PCIe, plus mob sizes and eye heights by id instead of a binary search of names | 857 -> 980 fps (two runs each) | yes |
| Entity instances in cached system memory too | 981 -> 984 fps, within noise | no |

- The text copy was ~1.4 MB a frame (each tag's glyphs twice, for the
  see-through and normal passes) into write-combined VRAM: 9% of the
  frame, now about 5%. The GPU reads the text from system memory: its
  entity pass (text included) went 0.18 -> 0.23 ms, while the CPU
  saves about 0.15 ms a frame.
- `EntityDimensions::of` / `eye_height` were called several times per
  entity per frame (bounds, eye position, render info); a table by
  `EntityKind` id, built once, replaces the name search.
- What's left on top: entity posing (`compute_anim`, ~10%: rig programs
  and pack animations that change every frame, so nothing to cache),
  name tags (~19% with building, copying and uploading), held-item arm
  frames (reusing the pose memo already). The real fix for name tags is
  placing them on the GPU: upload each tag's glyphs once while its text is
  unchanged and only its position per frame (a few KB instead of 1.4 MB).
  It touches the shader pack text path (`gbuffers_entities_translucent`),
  so it's its own piece of work.

### Round 2: balancing the frame

Each change against the one before, two runs each:

| Change | Busy hub | 1% low | Kept |
|---|---|---|---|
| Name tag text written once: the see-through shader halves its alpha (no shader pack) | 999 -> 1,090 fps (GPU 0.30 -> 0.27 ms) | 498 -> 526 | yes |
| Renderer and game state boxed, so the per-frame phase move is pointers | 1,089 -> 1,106 | about the same | yes |
| Interpolated sprites mixed in integers; rig pose scratch lists kept between calls | 1,102 -> 1,121 | 529 -> 663 | yes |
| Pose memo searched in halves instead of from the front | 1,112 -> 1,128 | about the same | yes |
| Posing every mob in view on rayon's threads ahead of the draw | 1,119 -> 267 fps; 414 with the locks below fixed | 670 -> 120 | no |

- Parallel posing (`docs/eternal/reverted/2026-12-17_parallel_posing.diff`)
  first queued on three global locks every pose takes (the rig program
  cache, which compared every part name while held; the frame clock; the
  continuous-yaw table). With those made a read lock, atomics and shards
  it was still 414 fps: rayon's workers spin between jobs, and at 1,000+
  frames a second they never sleep (about 1,100 samples each against
  ~100 for any thread before), taking the main thread's core time, while
  the main thread blocked waiting on them (15% fewer samples on it).
  Posing is a tenth of a 0.9 ms frame, so a hand-off per frame can't pay;
  it might for a dedicated pool that sleeps, or far more mobs.
- The 1% low jump came from allocations: two lists per mob per frame in
  `apply_local` and pose lists grown one entry at a time.
- Main thread after round 2: entity draw ~23% (posing ~10%, armour ~6%,
  draw calls ~6%, instance copy ~4%), name tags ~9%, building
  `EntityRenderInfo` ~7%, HUD ~4%, present ~4%. No one item dominates any
  more; the next step down is the GPU-placed name tags above, or skinning
  in the vertex shader (one draw per mob group, not per part).

### Round 3: fewer entity draws (2026-12-17)

Busy hub (`perf/eternal_lobby_heavy`), two runs each:

| Change | fps | GPU | entity pass |
|---|---|---|---|
| Before | 1,124 | 0.28 ms | 0.21 ms |
| Multi-draw indirect alone | 1,151 | 0.38 ms | 0.32 ms |
| Equipment batched across wearers, plus indirect | 1,176 | 0.13 ms | 0.07 ms |

- Indirect draws alone (each run of parts sharing a mesh and texture as
  one `vkCmdDrawIndirect`) saved CPU but cost the GPU 0.1 ms: the command
  processor fetches each command's arguments, and the hub had about a
  thousand one-instance armour draws (one per part per wearer per layer).
- The real cause was those draws: armour was the only equipment not
  grouped the way mob bodies are. `EquipmentBatch` collects each layer by
  (mesh, texture, layer rank) across wearers and emits one instanced draw
  per part, base layers before the layers over them. The entity pass fell
  from 0.21 to 0.07 ms.
- With the draws batched, indirect is no longer a GPU cost and stays a
  small CPU gain: busy hub 1,167 vs 1,163 fps, the mixed-mob scene
  (`perf/entity_features_mobs`) 2,659 vs 2,615 fps on vanilla packs.
  `ETERNAL_PERF_OFF=indirect` turns it off for measuring.
- Full vertex skinning (part index in the vertex, part matrices in a
  storage buffer, one draw per mob group) would cut the remaining draws
  further, but the entity pass is now 0.07 ms and the per-part draws left
  are a few dozen; not worth a second vertex path through every shader
  pack's entity programs.

Then posing and uploads, against the build above (three runs each):

| Scene | Before | After |
|---|---|---|
| Busy hub | 1,168 fps | 1,227 fps |
| Mixed mobs, vanilla | 2,640 | 2,801 |
| Mixed mobs, entity-features pack | 1,556 | 1,732 |
| Mixed mobs, pack features off | 2,070 | 2,318 |

- Part transforms: each part scanned every anim entry for its own
  (`local_transform` was 15.8% of the mixed scene). Past 256 (entry, part)
  pairs the entries go into a per-part table first; below that the scan
  is cheaper and stays.
- The first try built the rotation with glam's `Mat3::from_euler`, which
  isn't inlined: 2.1% of the hub and a 1.7% loss there. The ZYX product
  is now written out from the three sines and cosines, and the matrix
  built directly (rotation columns scaled, pivot last) instead of four
  `Mat4` products.
- Entity instances and ground-shadow vertices live in cached system
  memory (`HostStream`), like name tag text: they're rewritten whole each
  frame, and the copy into video memory was the largest memcpy. +4% in the
  mixed scene, GPU +0.01 ms. `ETERNAL_PERF_OFF=stream` puts them back.
- The anim memo (held items and worn heads pose a mob before its body
  draws) copied a whole `PartAnim`, three lists, on every lookup. Lookups
  now borrow it, and the camera pass, its last user, takes it; a pack's
  shadow pass, drawn first, still copies. Mixed mobs +1-3%, hub level.

### Round 4: a shader pack's CPU encode (2026-12-17)

Profiled the Complementary Unbound scene's CPU side (samply). Kept, two
runs each against the build before:

| Scene | Before | After |
|---|---|---|
| Pack scene, CPU encode (3 views) | 0.86 / 0.94 / 1.66 ms | 0.80 / 0.87 / 1.44 ms |
| Vanilla distant terrain, fps (3 views) | 2,145 / 2,000 / 2,605 | 2,243 / 2,075 / 2,710 |

Pack fps is level: that scene is GPU-bound, so encode time is the number.

- Translucent section order (`water_runs`) looked each water section's 26
  neighbours up in a SipHash map and allocated a list per section, every
  frame while sections streamed in: 28% of the pack frame's CPU. It now
  uses a dense grid (a map only past half a million cells) and reused
  scratch. A unit test compares it with the old version on random input.
- A pack's uniform blocks were built every frame with a new list per
  uniform and a scan of the custom uniforms by name. Custom slots are now
  found once per program and bytes written in place.
- The render-pass and framebuffer caches hash with foldhash (SipHash showed
  at every pass begin).
- The Hi-Z levels load instead of clearing: the full-screen triangle writes
  every texel, and RADV clears small mips by drawing, a dozen a frame.

The glass view's timing had varied from 2.6 to 11.6 ms of pack water
between runs: the script waited a guessed 8 seconds after filling twenty
layers of glass, and some runs timed it before every layer had meshed. The
GPU-heavy scripts now wait for the terrain to settle; the full stack is
11.5 ms of pack water, Complementary's own per-layer shading.

## Real server lobbies, profiled (2026-12-17)

Profiles from Hypixel's Bed Wars lobby, Minehut's hub and Minekeep's hub,
joined one at a time with the user's account, standing still, 75 seconds
each with samply (Fresh Animations on). The test hub has none of what
these lobbies are full of: hundreds of signs, text-display holograms,
and heads and chests in every column. Each fix below was found in one of
them and kept.

| Change | Where it showed | Its share before |
|---|---|---|
| Entity culling rechecks once a tick (50 ms), not every 8 frames | Hypixel | 15% (retraced every entity every 1.6 ms at 5,000 fps) |
| Name tag text worked out once a tick per entity; glyphs laid out once per text | Hypixel | 12% |
| HUD vertices in cached system memory | Hypixel | 2.5% (the sidebar and scoreboard) |
| Text displays keep their split lines (vanilla `TextDisplay.cacheDisplay`) | Minehut | 15% |
| ... and their glyphs laid out, placed by the pose each frame | Minekeep | 9% |
| Signs: each column's signs listed once per change | Minehut | 8% (scanned every block entity in 81 columns) |
| Signs keep their styled faces, the renderer compares pointers | Minehut | 4% |
| Rare block entities (beacons, portals, spawners, vaults, campfires) found by a per-column kind mask | Minekeep | 7% |
| Fresh Animations: `if`, `&&` and `||` evaluate only the branch taken, as OptiFine's do | Hypixel | part of 12% |

Minehut, same lobby before and after (different spawn spot): 1,752 fps
average and 584 1% low, then 2,378 and 687. Hypixel spawned a crowd on
the second join, so its two runs aren't comparable; the culling and name
tag costs left its profile's top. On the local busy hub: 1,224 to 1,268
fps from the name tag and culling changes; the HUD and sign changes are
level there (it has one hotbar and 25 signs).

What these lobbies still spend on is per-entity work that changes every
frame: Fresh Animations' expressions (about 12% in a Hypixel crowd), mob
posing, and gathering each entity's light and extras.

### Fresh Animations' expressions (2026-12-17)

`perf/eternal_fa_crowd` (128 villagers, 64 zombies, 64 pigs, Fresh
Animations) spent 68% of its frame in the expression interpreter. Each
step measured against the one before, two runs each:

| Change | fps | 1% low |
|---|---|---|
| `if`, `&&`, `\|\|` jump over the branch not taken | 159 → 160 | level |
| Constants folded when compiling (`torad(20)`, `pi / 5`, `-1`), never across where a branch lands; unseeded `random()` stays a call | 160 → 172 | 143 → 157 |
| Ops 8 bytes instead of 16; a constant right side folded into its operation (`x * 2` is one op); one stack reused for a mob's expressions | 173 → 193 | 155 → 172 |
| The four arithmetic operations with a constant, variable or input right side as one op each; `sin`, `cos`, `torad` and constant-bound `clamp` as their own ops; stack checks dropped (the compiler proves the depth) | 192 → 241 | 171 → 207 |
| A frame's pack-animated mobs posed across 2 to 8 threads of their own, once there are 16 or more; a mob's variables are taken out of the shared store for its evaluation rather than evaluated under its lock | 242 → 809 | 204 → 316 |

Pack poses are unchanged: the four Fresh Animations scripts pass and the
unit tests check folding against branches. The busy hub has no pack
animations and is level (1,334 vs 1,321 fps). Posing vanilla mobs on
threads was measured and dropped earlier (rayon's workers spin, and a
1,000 fps frame's posing is too small to split); pack animations are
around 30 times the work per mob, and the threads are their own pool, so
a frame never waits behind chunk meshing.

## Shader pack pipelines made on the compile worker (dropped, 2026-12-17)

The idea: build a pack's graphics and compute pipelines on the worker that
already compiles its GLSL, so switching packs or dimensions has no long
frame. The patch is in `reverted/pack-pipelines-on-worker.diff`.

Measured first: with the pipeline cache warm, the render-thread part
(`PackRenderer::with_programs`, Complementary) takes about 24 ms, once per
pack switch, dimension change or option reload. The patch needed the
device shared with the worker through an `unsafe` Send wrapper (the
`Context` owns it inline), a boxed `Context`, and cancellation and join
paths for jobs no longer wanted: about 2,000 lines for one 24 ms frame at
a moment that already shows a loading change. Not worth the risk. The
larger left-over cost the patch found is the 20 or so blocking submits in
`create_target_mips` and the pack's built-in textures, which could go
through the frame's own commands instead.

## Terrain video memory: smaller quad records (measured, not done, 2026-12-18)

Singleplayer at render distance 16 holds 420 MB of video memory, 224 MB of
it the terrain arenas (eight of 28 MB). Logged fill: 92-96% used standing
still, about 85% after flying, so there is no empty room to hand back; the
last arena is the only part not full, and smaller arenas would save at most
a few MB for more draw calls.

The 56-byte `PackedQuad` keeps per corner a 48-bit position, a 24-bit UV,
sky, block light and ambient occlusion (12 bytes). Ways to shrink it, and
why they were not done:
- Two corners plus derived ones: fluid tops are not parallelograms (four
  heights), so every quad still needs four positions.
- A UV rectangle and a per-corner pick: water's flowing UVs are rotated by
  the flow angle, not a rectangle.
- Fewer bits everywhere (positions at 1/512 block, UVs at 10 bits, 6-bit
  smooth light): 48 bytes, 14% (about 32 MB) saved, with precision loss
  in rotated models and HD water. Not worth a format change that every
  shader pack path reads.

## Two submits a frame, only the second waiting for the image (dropped, 2026-12-18)

At 4K under Complementary (`site_singleplayer_pack`), a quarter of frames
took over 7 ms, almost all of it in `frames.wait`, while each frame's GPU
stamps still summed to 4.2 ms: the GPU sat idle between frames. The frame's
one submit waits on the acquire semaphore at `COLOR_ATTACHMENT_OUTPUT`, which
holds back every colour write in the batch, the pack's gbuffer and
composite passes included. `Frames::split` ended the first command buffer
before the swapchain pass and submitted both in one `vkQueueSubmit`, only
the second waiting.

Measured interleaved, three pairs: 202/228/229 fps (1% low 104/123/183)
with the split against 209/228/229 (99/180/187) without. Run-to-run swings
dwarf any difference; GPU time stayed 4.24 ms. The gaps don't come from
the image wait. Diff: `reverted/split-present-submit.diff`.

## Posing split into longer runs (dropped, 2026-12-18)

After the posing locks were fixed (`dd3d7cf1`), the posing threads still
spent a quarter of their samples yielding and stealing work. Giving the
parallel posing a minimum run length (`with_min_len`, a few runs a thread as
`wear_chunk` gives the equipment pass) made the busy lobby slower: four
pairs, 2,328 against 2,350 fps, 1% low 1,430 against 1,455. Poses differ
in cost (pack-animated mobs take about twice as long), and single-mob
splitting keeps the threads evenly loaded; the yielding is idle threads
waiting, not lost work. Diff: `reverted/pose-split-min-len.diff`.

## A reload's reading half moved off the frame thread (not done, 2026-12-18)

A pack reload reads the new resource view on the frame thread (fonts,
model files, every texture's `.mcmeta`), then bakes and stitches on a
worker. Logged as "Resource reload read in": 145 ms for MineTanki's server
pack (its build then takes 1.8 s on the worker), 28-30 ms for Minehut's
pack and the test pack. Moving it means making the resource manager
usable from other threads, which it isn't (zip readers and caches are
thread-local), for a one-off pause behind the pack's loading screen. Left;
the log line stays, to see packs where it grows.

Also not done: a pack whose vertex or gbuffer stage writes images on a GPU
without `vertexPipelineStoresAndAtomics` / `fragmentStoresAndAtomics`
(phones; every desktop GPU has both) would need the translator to stub
images per stage, where it now declares them once for both.

## Where to look next

These are the remaining real costs, measured in the GPU-heavy scenes:

- the built-in shader's G-buffer pass (about 0.6-0.7 ms, shading-bound) and its
  deferred lighting;
- shader-pack passes: Complementary's composite stack, and its water stage
  through stacked glass (about 9.5 ms in the glass view, which is the pack's
  own cost);
- pack shadow passes for packs where Shadow Updates cannot apply, because
  their shadow pass also draws entities and uses its own matrix.
