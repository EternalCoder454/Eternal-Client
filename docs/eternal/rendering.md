# Rendering

How the frame is drawn now: the Vulkan layer (`eternal-rhi`), the frame
(`eternal-render`, `renderer/mod.rs`), terrain meshing and drawing
(`eternal-terrain`), culling, lighting, block entities, particles, distant
terrain, and the video options that steer them. Shader packs are in
[shaderpacks.md](shaderpacks.md), entities in [entities.md](entities.md),
items, maps and item frames in [items.md](items.md), CPU and memory work in
[performance.md](performance.md).

## The GPU and the frame

- **Pipeline cache**: GPU pipelines are made through a Vulkan pipeline cache
  saved to `cache/<version>/vulkan_pipelines.bin` and read back on the next
  start when it is the same GPU and driver
  (`renderer/rhi/vulkan/pipeline_cache.rs`), so drivers without a shader
  cache of their own don't compile every shader at each launch.

- **No GPU idle-waits for skins and heads** (`renderer/util.rs`
  `Retired`): when a player leaves, a skin is replaced, or a menu's player
  heads change, the old textures used to be freed by waiting for the GPU to
  finish everything queued (`wait_idle`), stalling the CPU and then leaving
  the GPU with nothing to draw. They now wait out the frames in flight and
  are freed then, with no wait. A leaving player's skin was also freed while
  frames in flight could still draw it; that can't happen now.

- **Audit 5 renderer fixes** (`dyn_light.glsl`, `gui_item_scratch.rs`, `menu_overlay.rs`, `distant/gpu.rs`):
  - Dynamic lights are uploaded camera-relative (`CameraUniform::with_dynamic_lights`, once a frame) and the shader compares squared distance to the radius, taking the `sqrt` only inside it. Same values as before. `perf/eternal_dynlights_many` (headless, tiny scene): Fancy 7054 fps, terrain 0.09 ms, before and after, so no measurable gain there; kept because it is free.
  - The GUI item pass reuses its collections (`GuiItemScratch`) instead of a `HashSet`, UV map and bake list a frame. A chest of 27 glinting items plus hotbar (`perf/eternal_enchanted_chest`): 6745 fps before, 7028 after (noise level); the glint re-bake costs about 0.01 ms of GPU there, and the glint is drawn from the model's own UVs, so a 2D overlay could not match vanilla pixel for pixel. Enchanted icons still bake every frame, as in vanilla.
  - No more `wait_idle` mid-frame for glyph page growth (copy on the frame's encoder, old pages retired), the GUI item atlas (same-size atlas is reused with every slot stale; a new size is cleared on the encoder and the old one retired) and leaving the spider effect (targets retired). Tests: `ui/obfuscated_cjk_title` (grows 32, 64 layers), `items/eternal_atlas_retarget`, `player/spectator_effects`. Entity-outline and post-effect resize only run after the swapchain-recreate wait, so they stay.
  - **Frames in flight** stay at 3 (`MAX_FRAMES_IN_FLIGHT`): 2 was measured and dropped. `perf/eternal_shadow_pack` 1% low fell from 260 to 210-229 fps, `perf/eternal_lobby_heavy` was flat and `perf/uncapped` mixed.
  - The distant terrain quad arena starts at 64 MiB (128 MiB at a distant distance of 32 chunks or more, where it would double into that anyway) and doubles (copied on the frame's encoder, old buffer retired) when half full or a section waits, up to the old `min(512 MB, VRAM/8)`. `world/distant_crossfade` settles at 128 MiB, so about 384 MiB less video memory there; the eviction behaviour at the cap is unchanged. It was already not allocated while distant terrain is off.

- **Chunk buffer growth without GPU stalls** (`renderer/chunk/buffer.rs` `Garbage` queue and `retire_garbage`, `quad_indices.rs` `ensure` returns the old buffer): growing the section meta, order, visibility, indirect and quad-index buffers no longer calls `wait_idle`, and the grown quad-index buffer's fill is queued with `Device::try_submit_unwaited` (a barrier at its end orders it before later frames' index reads) instead of a copy the CPU waits on, its staging freed once its fence signals; the old buffers and cull bind groups are freed `MAX_FRAMES_IN_FLIGHT` frames later. `DrawList::bind` also retires its old bind group instead of freeing it while a frame in flight could still use it. The stall measured ~20 µs on an idle GPU, so the win shows only under heavy GPU load (shader packs). RADV exposes no transfer-only queue family unless `RADV_PERFTEST=transfer_queue`, so uploads stay on the graphics queue (they cost ~0 ms). Test: `perf/eternal_grow_distance`.

### GPU profile: small BAR, Reflex, Anti-Lag

`renderer/rhi/vulkan/gpu_profile.rs` reads the GPU at startup (vendor,
discrete or integrated, CPU-visible VRAM, a transfer-only queue, the
low-latency extensions) and logs one line, also in F3's GPU card. On a
small BAR window (256 MB, no Resizable BAR) uploads of 4 MB and up go to
system memory (`Allocator::set_large_host_outside_bar` in
`pomme-gpu-allocator`). NVIDIA Reflex (`VK_NV_low_latency2`) or AMD
Anti-Lag (`VK_AMD_anti_lag`) pace frames when the driver offers them;
Anti-Lag only with `ETERNAL_LOW_LATENCY=1`, since on RADV its per-frame wait
cost a quarter to two fifths of the frame rate wherever the CPU sets it.
`ETERNAL_GPU_PROFILE=generic`, `ETERNAL_LOW_LATENCY=0` and
`ETERNAL_FORCE_SMALL_BAR=1` override. See PERF_DECISIONS, audit 8.

## Video options and frame pacing

- **Mipmap Levels** (Video Settings, 0 to 4) rebuilds the block atlas when
  Video Settings closes. **Particles** (All, Decreased, Minimal) thins out
  server particles as vanilla's option does.

- **More video options** (Video Settings > Quality): Smooth Lighting, Leaves
  (Fancy or Fast), Biome Blend, Entity Distance, Weather Radius, Cloud Range
  and Anisotropic Filtering (off, 2x to 16x, used once mipmaps are on).
  Meshing options remesh the world when they change.

- **Render Scale, VSync modes** (`renderer/world_scale.rs`, `shaders/world_upscale.frag`, `renderer/vsync_mode.rs`, `rhi/vulkan/swapchain.rs`, small hooks in `renderer/mod.rs`, `in_game.rs`, the menu): Video Settings > Quality > Render Scale (50–150%) draws the 3D world, shader packs included, into its own image that is bilinearly upscaled (4-tap average above 100%) before the HUD, text, menus and post effects draw at native size; Upscale Sharpening adds our own GLSL implementation of AMD CAS (MIT). At 100% there is no extra image or pass. VSync is Off (Immediate), Mailbox or On (FIFO), each falling back to what the device offers; old `true`/`false` load as On/Off. The GPU cull pass (0.01 ms at render distance 12 on a 7900 XTX) beats a CPU frustum test (~34 µs before upload), so GPU culling stays. Tests: `world/render_scale`, `perf/eternal_lobby_heavy_scale{50,75}`, `perf/eternal_shadow_pack_scale{50,75,100}`.

- **Unfocused FPS** (Video Settings, `ui/menu/unfocused_fps.rs`): Off, 15,
  30 or 60. A windowed or borderless window without focus draws at most that
  many frames (never raising a lower limit); focus returns it to Max
  Framerate at the next frame. Scripts and benchmarks are never throttled
  (`attended`). Test: `ui/unfocused_fps` plus unit tests for the settings
  round trip.

- **Frame pacing** (`app/frame_pacing.rs`): menus outside a world run at
  the monitor's refresh rate instead of vanilla's 60. With VSync on, a Max
  Framerate at, above or within 20% under the refresh rate (the default 120
  on a 144 Hz monitor) is left to VSync, which paces frames evenly; a cap
  just under the refresh rate shows frames for one refresh or two by turns.
  A lower cap, chosen to save power, still applies.

- **4K screenshots**: F2 draws the next frame once at 3840 × 2160 off
  screen (the HUD scaled to match), whatever the window's size, then the
  window carries on at its own size (`Swapchain::begin_offscreen`,
  `Renderer::request_screenshot`). A window already 4K or larger is shot as
  it is. The PNG is written with the best lossless compression and adaptive
  filtering, and F2 copies the image to the clipboard too
  (`renderer/screenshot.rs`, through `arboard`). Test: `ui/screenshot_4k`.

## Terrain

- **Shared quad index buffer**: sections store no indices. The mesher lays
  each section's vertices out four to a quad in draw order, and every draw
  reads one shared `0 1 2 2 3 0` pattern buffer
  (`renderer/chunk/quad_indices.rs`), as Sodium does. An arena drops from
  176 MB to 128 MB, and uploads carry no index bytes.

- **Terrain quad records** (2026-12-16, `eternal-terrain/src/chunk/mesher.rs` `PackedQuad`, `eternal-render/shaders/terrain_quad.glsl`, `eternal-shaderpack/src/prelude.rs` `pomme_fetch_vertex`): terrain is stored one 56-byte record per quad instead of four 20-byte vertices (80 bytes), 30% less terrain memory in VRAM and in uploads (render distance 32 peaked near 960 MB of arenas; about 270 MB less). What a quad's corners share (sprite and face, block state, tint, face shade) is stored once; each corner keeps its position, block light, ambient occlusion and UV with sky light. The vertex shaders, vanilla's and a shader pack's, read the record from a storage buffer by `gl_VertexIndex` (quad `>> 2`, corner `& 3`), so the pipelines have no vertex attributes for terrain; vanilla binds each arena or moving-block buffer as set 3 (`ChunkPipeline::bind_quads`, one cached set per buffer id, freed 16 frames after its last use), a pack the set 2 arena binding it already had for `at_midBlock`. Checks: the mesh hashes of all four `--mesh-hash` scenes are unchanged (the records decode to the exact old vertices); a unit test packs and decodes a quad; every fixture pack's programs compile; `world/deterministic` screenshots are pixel-identical to the old format, pistons mid-push draw the same. Speed (4K, `perf/eternal_gpu_heavy`, the old and new builds back to back): terrain 3.22 to 1.97 ms and 2.67 to 1.81 ms of GPU time in the two busy views, 221 to 321 fps and 227 to 304 fps; the shader pack scene 15.2 to 16.1 fps.

- **Atlas UV in the vertex shader** (audit 7 item 1, `atlas_sprite.glsl`
  `atlas_sprite_uv` / `sample_atlas`): terrain vertex shaders (vanilla
  `chunk.vert`, native G-buffer and shadow) resolve each sprite's atlas rect
  once per vertex instead of every fragment reading the rect SSBO and
  `textureSize`; the mapping is affine, so the interpolated UV is the same.
  Chunk fragment shaders read the fog colour from the camera UBO instead of a
  varying. Vanilla `perf/eternal_gpu_heavy`: terrain 0.24 to 0.22 ms GPU,
  +5-10% fps; Eternal Classic: native shadow 0.32 to 0.30 ms, about +2% fps.
  Pixels: vanilla shots match within noise; native shots differ only on
  waving leaves and drifting cloud edges (time-driven), not on terrain.

- **Fog environments and screen effects** (`renderer/fog.rs`
  `frame_fog_color`, `effect_fog`; the client's `fog_effects`,
  `lightmap_info`, `tick_screen_effects`): vanilla's `FOG_ENVIRONMENTS` in
  order. Lava fogs orange a block out (5 with fire resistance, half the
  render distance for spectators), powder snow pale blue at 2 blocks,
  blindness black to 5 blocks (fading back over its last second), darkness
  to 15 blocks with its 22-tick blend, then water and the atmosphere. A boss
  bar's `create_world_fog` pulls the atmosphere in, its `darken_screen`
  dims fog and lightmap (`darkenWorldAmount`, +0.05 a tick, -0.0125 after);
  night vision brightens fog and lightmap (flickering over its last ten
  seconds); darkness pulses the lightmap and lowers the gamma. A shader pack
  sees `isEyeInWater` 2 and 3, `nightVision` and `darknessFactor`. Test:
  `world/effect_fog`. Under water the fog's end opens from a quarter to
  full over 30 seconds (`LocalPlayer.getWaterVision`).

- **Single-biome tint fast path** (`renderer/chunk/mesher/uniform_tints.rs`, `// Eternal:` hooks in `mesher.rs`): when every biome cell a column's Biome Blend can read is one biome, grass, foliage, dry foliage and water tints are computed once per column instead of blended per face (swamp grass, which varies by position, still blends). Mesh hashes are identical; unit tests put one different cell at every corner and Y edge of the kernel's reach at radius 0, 2 and 7 and check the slow path takes over, and one just outside keeps the fast path. `--cpu-bench mesh`: foliage at blend 7 9.8 → 1.6 ms, plains at blend 2 1.36 → 0.56 ms. `POMME_BENCH_BLEND=<r>` sets the radius for benches and mesh hashes.

- **Slime's inner cube isn't shadowed by slime** (`block_lighter.rs`
  `ambient_occlusion`). Vanilla, and Sodium, shade slime as a solid block
  (0.2, from its full collision box), so the cube inside each slime block
  was darkened by its own shell and its neighbours': on a slime floor its
  sides went nearly black. For a face inside a block that joins its own
  kind (vanilla `skipRendering`), blocks of that kind now shade like
  glass. Everything else shades as vanilla: the stone under a slime floor
  still darkens the inner cubes' feet, and slime still darkens blocks
  beside it. Tests: `slime_doesnt_shadow_the_cubes_inside_slime`,
  `blocks/eternal_slime_shading`.

- **Ice and water**: ice over water showed holes, stripes along chunk
  borders and seams by icebergs, because Pomme drew translucent terrain in
  no particular order with depth writes off. Each section's translucent
  quads are now sorted far to near when meshed and re-sorted as the camera
  moves (`renderer/chunk/translucent_sort.rs`), as vanilla's
  `TranslucencyPointOfView` does. Sections are drawn far to near too: a GPU
  pass (`water_order.comp`) writes the visible sections' water draws in an
  order the CPU works out when the eye changes block, keeping each section
  after the touching ones farther away while grouping draws by vertex arena
  (`Lists::water_order`). Test: `blocks/ice_over_water`.

## Culling

- **Block-face culling**: each section's solid and cutout quads are sorted by
  facing (`renderer/chunk/face_groups.rs`), and `cull.comp` skips the groups
  that face away from the camera across the whole section, as Sodium does.
  About a third fewer triangles reach the GPU.

- **Entity Culling** (Video Settings > Performance, on by default) hides
  mobs the terrain hides: first sections the occlusion walk can't see, then
  rays from the eye to each entity's box through solid blocks, cached per
  entity and rechecked a few dozen a frame
  (`pomme-client/src/app/phases/entity_culling.rs`). Glowing entities and
  shadow passes still draw them.

- **Leaf Culling** (Video Settings > Performance, on by default):
  a leaf face looking into the canopy is skipped once three leaves lie in
  front of it, the depth mode of the More Culling mod. The outer layers
  draw exactly as vanilla's do, gaps and all, so trees look the same from
  outside; only faces buried behind them go. In a dense oak canopy that is
  48% fewer leaf quads and 42% fewer quads in all. Test:
  `blocks/leaf_culling` (shots `off` and `on`).

- **More Culling, the rest** (our own code; `renderer/chunk/leaf_culling.rs`, `renderer/cull_options.rs`, `app/phases/more_culling.rs`, `app/phases/beacon_beam.rs`, hooks in `mesher.rs`, `non_living.rs`, `sign_text.rs`, `renderer/mod.rs` `box_occluded`, `in_game.rs`, `core.rs`): Leaf Culling has modes Off, Depth (default), Check (a face goes only when the leaf in front and the block behind are both leaves) and Fast (every leaf-against-leaf face); old `true`/`false` settings load as Depth/Off. Beam Culling builds the end-gateway and beacon beams in 16-block runs and skips those outside the view or behind terrain; Sign Text Culling skips text whose face points away; Frame Culling skips paintings' back and edge faces from inside and occluded item frames' contents; Weather Culling skips rain and snow columns the occlusion graph hides. Culled and unculled shots of the same scenes are pixel-identical. Not done: scaffolding (its holes show the shared faces). Tests: `blocks/eternal_leaf_modes`, `eternal_more_culling`, `eternal_more_culling_beam`, `eternal_more_culling_weather`; `perf/*_nocull` comparison scenes.

- **Cull counts only with F3 open** (audit 8 V6; `renderer/chunk/buffer.rs` `set_cull_stats`, hooks in `renderer/mod.rs` and `in_game.rs`): the GPU cull's per-frame count readback (F3's section and triangle counts) is skipped while F3 is closed; the test harness keeps it unless `ETERNAL_NO_CULL_STATS` is set. Water re-sorts only when a translucent segment changed (`water_dirty`) and reuses its scratch Vecs. `perf/eternal_grow_distance` view c 4248 → 7796 fps (pass 1 4746 → 5670), other views flat.

- **Name tags off screen** (`app/phases/nameplate_cull.rs`, hook in `in_game.rs`): an entity whose box (grown half a block, plus a block of margin) is outside the frustum shows no name tag and its scoreboard line isn't formatted, as vanilla extracts name tags only for entities that pass `shouldRender`.

- **Beacon beams** (`world/block_entity_client.rs` `BeaconClient`, `app/phases/beacon_beam.rs` `push_beacon`): vanilla `BeaconBlockEntity.tick` and `BeaconRenderer`. Each tick the client scans the column above a beacon: its own white, then the first stained glass or pane's colour, each later change mixed with the section below (`ARGB.average`), nothing once a block of light dampening 15 (bedrock aside) is reached. The pyramid's layers (`updateBase`, `BEACON_BASE_BLOCKS`) are counted every 80 game ticks; no beam without one. Eternal: the column is scanned whole each tick instead of ten blocks a tick, and the pyramid is first counted at once rather than at the next multiple of 80. The beam draws out to the render distance, off screen too, its top section 2048 tall, widened by the eye's horizontal distance / 96 unless the player looks through a spyglass. Tests: `blocks/beacon_beam`, `cargo test -p eternal-game beacon_tests`.
- **End flash** (`renderer/pipelines/sky.rs` `EndFlash`, `SkyStage::EndFlash`): vanilla `EndFlashState` and `SkyRenderer.renderEndFlash`. Every 600 ticks of game time gets one flash, starting up to 200 ticks in and lasting 100 to 380, its direction (up to 60 degrees over the horizon, any heading) drawn from a Java `Random` seeded with the span number, so every client sees the same flashes; it brightens and fades as a sine over its length and draws `environment/celestial/end_flash.png` additively after the End sky. Packs see it as a textured sky element. Not done: the `weather.end_flash` sound, and the flash's lift of the End's lighting. Tests: `cargo test -p eternal-render sky` (spans, intensity, and Java's `nextInt` against the JVM's own values).

## Lighting and camera

- **Dynamic Lights** (LambDynamicLights-style, our own code; `renderer/dynamic_lights.rs`, `app/phases/dynamic_lights.rs`, `shaders/dyn_light.glsl`, one-line hooks in `camera.rs`, `map.rs`, `renderer/mod.rs`, `in_game.rs`, `entity/mod.rs`): the nearest 64 light sources within 160 blocks (held and dropped light items by their block's emission, lava buckets, blaze rods, burning and glowing entities, blazes, magma cubes, glow squids, swelling creepers, primed TNT, lit furnace minecarts, players) ride on the camera uniform, and the terrain and entity vertex shaders raise block light to `level - distance`. No re-lighting or re-meshing; light passes through walls, as in the mod. Settings: Dynamic Lights Off/Fast/Fancy (default Fancy; Fast refreshes other sources twice a second) and Entity Dynamic Lights. Test: `world/eternal_dynamic_lights`.

- **Near plane, FPS card, creative catalog**: the camera's near plane is vanilla's 0.05 (was 0.1): sprint-flying at FOV 110 widens the view to about 139 degrees, and at 0.1 the near plane's corners cut through a wall or ceiling you're pressed against and showed what was behind (x-ray at the screen edges). Ultrawide screens still clip slightly, as in vanilla. Tests: `world/fov_sprint_fly_xray`, `world/near_plane_xray` (harness option `fov`). The FPS card counts its title row in its height, so the graph stays inside. The creative tabs add vanilla's component items (rockets of flight 1–3, ominous bottles, potions, splash and lingering potions, tipped arrows) and 145 missing plain items in vanilla order (`ui/creative_firework`). Still missing: enchanted books, goat horns, suspicious stews, and 26.4 items the 26.3-generated registry lacks (ice ball, frostbite egg, brittle ice, icicle, ice crystal, dry grass, packed-ice and snow brick sets, calcite stairs/slabs/walls/bricks).

## Block entities

- **Batched block entities** (Enhanced Block Entities style, our own code): chests, shulker boxes, banners, decorated pots and old-asset signs are kept per chunk column (`world/block_entity_render.rs`). A column's list is rebuilt only when one of its block entities, or the block one stands in, changes (`BlockEntities::stamp`), when its light changes (a new light `Arc`), or when resources reload. Each frame checks each section's visibility (occlusion, the frustum, 64 blocks) and fills in only lids, banner sway and pot wobble. Without a shader pack each part is an instance of the entity pipeline, grouped by texture: a few dozen draws for any number. In a field of 2,900 (`perf/eternal_block_entities`): 504 to 1,312 fps, 1% lows 350 to 635, GPU block-entity time 1.21 to 0.08 ms. Far patterned banners can differ by a few pixels from the old path (coplanar layers). `ETERNAL_BE_UNBATCHED=1` or the harness's `block_entity_batching = false` draws the old way (`blocks/eternal_block_entity_batching`). Also drawn this way (`world/block_entity_render_more.rs`, `world/block_entity_client.rs`, `renderer/block_entity_model_more.rs`), where the client drew nothing before: placed skulls and heads (all 7 kinds, floor and wall, player-head skins from the profile, dragon jaw and piglin ears moving while powered), the bell body (swings on its block event), the lectern's book, the enchanting table's floating book (turns to the nearest player within 3 blocks), and the conduit (shell, or cage, scrolling wind and eye when active). Campfire items draw through the item renderer (`app/phases/campfire_items.rs`). The mesher no longer draws skull and conduit block models as cubes. Conduit particles (nautilus, our port of vanilla's fly-towards particle) fly from the frame blocks and from its target to it; the open eye shows at 42 frame blocks and, as in vanilla, always faces the camera. Placed, held, worn, dropped and framed heads with a profile skin draw translucent, as vanilla does, so the hat layer's part-clear pixels show (batched path; the unbatched path and shader packs stay cut-out). The bell's swing is checked by a right click. Test: `blocks/eternal_block_entities_more`.

## Particles and block effects

- **Particles out of view build no quad** (`particle/cull.rs`): each frame a
  particle's billboard sphere is tested against the camera frustum (widened
  by about 7 degrees for view bobbing and hurt tilt) before its light is read
  and its quad built, in both the serial and the Async Particles paths.
  Vanilla 26.4 culls quad particles by their centre point
  (`QuadParticleGroup`), so the sphere keeps everything vanilla draws; the
  nautilus particle is never culled. With 16k particles
  all behind the camera (`perf/eternal_particles_behind`): 3.6k/3.3k to
  6.9k/5.4k fps on the first window, encode 0.16 to 0.04 ms; the later
  windows go from 1.0-2.6k to 2.9-4.7k fps. With them all in view
  (`perf/eternal_particles`) it is a wash (within run noise).

- **Async Particles** (Settings > Performance, on by default; harness option `async_particles`; `particle/asynch.rs`, `world/chunk/mirror.rs`): the 20 Hz particle tick (motion, collision, lifetime, light) runs on a rayon worker that builds the next particle list beside the last finished one, in the same order. Frames draw the last finished tick, interpolated as before, and hold at tick end if the worker runs late. A tick never waits for the job before it: if that job still runs, the tick's spawns are owed and its job starts as soon as the running one lands (checked each frame and tick); the main thread waits only when a second tick comes while one is still owed, so the drawn state lags at most one tick and no tick is lost. Only switching Async Particles off waits for every job. Collision and light read a `ChunkMirror` (shared handles to the columns near particles), so chunk updates never race with it. Spawns still queue on the main thread. Quads and vertices are built in parallel into reused buffers. With 14k particles the main-thread cost drops from about 3.7 to 0.5 ms a frame (`perf/eternal_particles` vs `eternal_particles_off`: fps 1379 to 2757, 1% low 237 to 578). Particle light lags real light changes by up to one tick. `particle_probe.rs` logs main-thread particle ms at debug level.

- **Block ambient effects, water splashes, model shading** (`world/block/animate.rs`, `particle/water.rs`): the client's random block-animation pass now acts: fire and soul fire crackle and smoke, torches smoke and flicker (soul torches with the soul flame), lava pops and rumbles, flowing water burbles, lit campfires crackle and throw embers; level event 1009 plays the fire extinguish sound. Entering water throws splash and bubble particles at the surface as vanilla's `doWaterSplashEffect` does. 26.4 models' `shade_direction_override` is honoured (fire's flames shade as up, so they're full-bright instead of dull). A lit campfire's block entity puffs its smoke (`campfire_cosy_smoke`, `campfire_signal_smoke`: `particle/campfire.rs`, vanilla `CampfireBlockEntity.particleTick`) and smokes over each slot that cooks; a lava pop leaves a smoke trail that thins as it ages (`LavaParticle.tick`). Water and lava drip through the block under them (`animate::fluid_tick`, vanilla `trySpawnDripParticles`): a drop hangs under the block, falls and splashes, or for lava cools from yellow to red and lands (`particle/drip.rs`, `DripParticle`); glass stops it. Still water and falling water hold blue-grey specks (`UNDERWATER`). Other mobs and players splash too when they touch water (`EntityStore.splashes`, the server sends their sound); every mob's water state is now probed with its own size. Tests: `blocks/eternal_fire`, `world/eternal_fire_singleplayer`, `blocks/eternal_fire_states`, `blocks/eternal_water_splash`, `blocks/campfire_smoke`, `world/dripping_water`, `entities/mob_water_splash` (which turn `deterministic` off: scripts start deterministic, which stops these random effects).

## Distant terrain

Under a shader pack, distant terrain draws through the pack's Distant
Horizons programs: see [shaderpacks.md](shaderpacks.md#distant-terrain-under-a-shader-pack).

- **Generate Distant Terrain** (Settings > Experimental, on by default;
  singleplayer, worlds with a sky): land past what you've seen is generated
  from the world's seed out to the Distant Terrain distance, nearest first,
  so you see that far without exploring. It's generated 16 × 16 chunks at a
  time, as the world's own stages make it, less what can't be seen from
  afar: terrain, caves and ravines, surface structures (villages, outposts,
  temples) with the terrain fitted around them, then trees, plants, snow,
  icebergs and ice spikes. Ores, underground structures and springs are
  skipped. Each square shapes the terrain two chunks past its edge and
  decorates one past it, so trees and houses on its edge come out whole and
  match the real world. Each column's sky light is worked out inside that
  column (`renderer/distant/pregen.rs`). A column takes about 6.5 ms on one
  thread (bare terrain alone took 3.8). SteelMC's full generation finishes
  about 45 chunks a second a thread; this does about 155, on half the cores,
  while the game runs. Generated columns are saved with the rest of the
  world's distant terrain, and the server's real chunks replace them as
  they load. A column anything was ever seen in is never generated over.
  The generator comes from a SteelMC patch: `generator/preview.rs`,
  `decorate_preview` in `feature/runner.rs`, `apply_preview_decorations` in
  `generator/vanilla.rs`, and `from_chunk` made `pub(super)`. Keep it when
  updating SteelMC. `cargo test -p pomme-singleplayer --release -- --ignored
  --nocapture` prints the rates and looks for a village.

- **Distant terrain per world on a server** (`renderer/distant/world_key.rs`).
  A proxy network (Velocity, Bungee) serves lobbies, minigame maps and the
  survival world behind one address, often with the same registries and
  `minecraft:overworld`, so terrain kept under the address alone drew one
  backend's world in another. A remote server's cache folder is now
  `distant_terrain/<address>/<block table>-<biomes>-<world>/<dimension>`, the
  world being `s` + 12 hex for a seeded world (hash of the hashed seed,
  dimension type, flat flag, sea level) or `u` + 12 hex for an unseeded one
  (the same shape, plus the default spawn to 64 blocks and the border's
  centre and whether it is vanilla size; the border's size is not used, so a
  shrinking minigame border makes no folder per game). 26.4 dropped the
  hashed seed from login and respawn, so on a 26.4 wire the seed is always 0
  and every world is the unseeded kind; a seed of 0 is not "don't persist",
  since that would switch the cache off for every 26.4 server. Every login
  or respawn (a proxy switch is one) puts the cache in memory only until the
  default spawn arrives (or the first column, for a server that sends none);
  what it held is written to the old world's folder and let go, then the new
  folder's terrain is meshed in, so nothing of the old world stays. The same
  world revisited gets the same name and its terrain back. Old folders
  (`<block table>-<biomes>` with no world part) are left alone, unused;
  nothing deletes them. Singleplayer worlds are unchanged. Unit tests cover
  the naming; no in-game script joins a remote server, and
  `world/distant_terrain` and `world/distant_crossfade` (singleplayer) pass.

- **Distant terrain looks and keeps better**, after a study of Voxy and
  Distant Horizons:
  - Ambient occlusion: where distant terrain is drawn into the frame
    (`distant_blit.frag`), each pixel is darkened by the terrain rising
    around it, 16 samples in a spiral turned a pixel at a time, worked out
    from depth alone, as both mods do. Gaps between trees, valleys and the
    foot of each step read as shaded, not flat. `DISTANT_AO_STRENGTH` in
    `pipelines/distant.rs` sets how dark, 0 for none.
  - Distance haze: from 40% of the way out to where distant terrain fades,
    land shades toward the fog's colour (Distant Horizons' far fog), so the
    edge melts into the sky.
  - Storage: sections are kept in region files, 16 × 16 sections of one
    level a file, each compressed with zstd, a byte an index for palettes
    of 256 or fewer (`renderer/distant/regions.rs`). On a generated world,
    113,000 sections went from 113,000 files and 659 MB on disk to 155
    files and 145 MB. Pomme's file per section (`sections-v2`) is read once
    and moved into `regions-v3` as each section is used, its old file
    removed only once the region holding it is written.
    `DISTANT_DIR=<dimension folder> cargo test --release migrate_a_real_world
    -- --ignored --nocapture` moves one and reports.
  - Cave culling: a solid block's face against air the sky never reaches,
    wholly below y 40, isn't meshed (`CAVE_Y` in `renderer/distant/build.rs`,
    Distant Horizons' default). On a generated world's level-0 sections that
    was 74% of the solid faces (`cave_culling_on_a_real_world`, ignored, like
    the migration).
  - Crossfade: from Render Distance 8, the chunks thin out in a dither over
    the last 15% before their edge (16 to 48 blocks) and distant terrain
    shows through, so the edge where chunks end doesn't show
    (`crossfade` in `pipelines/distant.rs`; `distant_setup.frag` leaves the
    pixels, `distant_blit.frag` draws over them, brought nearer so the
    chunks' water stays off them). Test: `world/distant_crossfade`.
  - Distant terrain only where the chunks show sky, the third idea taken
    from Voxy, was already Pomme's (`distant_setup.frag`).

- **Distant terrain's bound pass, 0.25 ms to 0.09 ms at 4K** (2026-12-16).
  The bound pass draws a box per run of drawn chunk sections so distant
  terrain stays out of the chunks; each ray across the land crossed the far
  sides of dozens of boxes. A box's side that the neighbouring column's
  drawn sections cover whole can't be where the ray leaves the chunks for
  the last time, so it isn't drawn: `BoundStore` keeps the four side flags
  in the box's height word (`BOUND_HIDDEN_SHIFT` in `distant/gpu.rs`) and
  `distant_bound.vert` collapses those faces, unless the neighbour is past
  the render distance and so not drawn itself. `perf/eternal_gpu_heavy` at
  4K and Render Scale 150%: 615 to 661 fps and 622 to 685 fps in the two
  land views. Per-pass distant times print with `ETERNAL_PACK_STAMPS=1`.

- **Distant terrain**: the blocks of distant terrain repeated their texture
  once per block again, not once per level-of-detail cell, so far blocks no
  longer look huge. After a resource pack reload the old meshes no longer
  draw other blocks' textures (planks and stone bricks) until rebuilt. Test:
  `world/distant_models_reset`.
