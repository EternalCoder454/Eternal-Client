# Performance: CPU, memory and measurements

CPU and memory work across the client, and the audits and benchmark scenes
that measure it. GPU and drawing work is in [rendering.md](rendering.md) and
[shaderpacks.md](shaderpacks.md); ideas measured and dropped are in
[PERF_DECISIONS.md](PERF_DECISIONS.md) and [changelog.md](changelog.md).

## Audits and benchmark scenes

- **Client-wide performance audit** (2026-12-13): the GPU frame is 0.04–0.18 ms (terrain largest); a busy HUD (`perf/eternal_busy_hud`) is a 0.12 ms frame; meshing is about 30 µs a section and a 921-chunk join takes 0.9 s; the tab list for 200 players builds in 31 µs (`--cpu-bench tab_list`); the client tick is about 0.3 ms. What's left in busy lobbies is spread over entity draw, nameplates and entity collection, none above 0.3 ms.

- **GPU-bound benchmark scenes** (`perf/eternal_gpu_heavy`, `perf/eternal_gpu_heavy_pack`): render distance 32, Distant Terrain 64, Render Scale 150% (the option's top), forest, hills, river and clouds, VSync and frame limit off; three 8 s windows (along the land, down a slope, and straight down through 20 stacked stained-glass panes). Base (df09cc2c) numbers on a 7900 XTX: vanilla 1940/1790/2430 fps, 1% low ~415 fps, encode 0.11 ms, gpu 0.49/0.54/0.40 ms (terrain 0.23 + distant 0.20; the glass view is mostly translucent 0.17) so the GPU is the bottleneck but only at ~0.5 ms, since vanilla is cheap on this card; with Complementary 320/315/83 fps, 1% low 157/156/65, encode 0.84-0.98 ms, gpu 3.1/3.2/12.0 ms (gpu wait 1.7-9.7 ms), clearly GPU-bound. `PackRenderer.gpu_timer` and `run_full_screen` stamps (`pack shadow/prepare/gbuffers/deferred/water/composite`) exist in `shaderpack.rs`; `render_pack_world` lends the renderer's timer to the pack, so the `gpu` breakdown lists them. Complementary in view A: shadow 0.78, gbuffers 1.41, deferred 0.13, water 0.28, composite 0.46 ms; in the glass view the water stage is 9.4 ms.

- **Audit 5, CPU side** (2026-12-14): (1) *Frame pacing*: advancing `last_frame` to the target time and a 50 us `PR_SET_TIMERSLACK` were tried and reverted: Linux's default slack is already 50 us, and headless `perf/eternal_capped_144` (new; `max_framerate` 144, vsync off) read 144.0 fps with 1% low 97.3 and worst frame 11.4 ms before, 95.5 and 10.8 ms after, so no gain. Windows needs nothing: std's `sleep` uses a high-resolution waitable timer there. The `frame_times` report line now also gives the interval's standard deviation (`sd`). (2) *Chunk packets on tick frames*: holding chunk and block packets in an ordered queue once the 3 ms chunk budget is spent on a frame that owes a tick (entity packets passing, everything else draining it first) was tried and reverted: an A/B of the same build with it on and off, two runs each, showed no consistent gain (`perf/eternal_grow_distance` worst frames 38.6/16.4 ms on against 14.3/17.1 ms off; `eternal_lobby_heavy` and `terrain_and_entities` within noise). (3) *`LivingEntity` 3136 -> 1168 bytes* (test `living_entity_size`): the ender dragon (1336 B), illusioner, boat, armadillo, warden, creaking, panda, copper golem, wither, guardian, allay, axolotl and sniffer sounds sit behind `entity::rare::Rare<T>`, a boxed state that reads as its default until written, so call sites are unchanged; `equipment` is a boxed slot array. Bee, fox and goat stay inline (12, 12 and 8 bytes: a box saves nothing). All 67 `entities/*` scripts pass. (4) *Mesher snapshot* (`mesher.rs`): the 3x3 columns and light are `[Option<_>; 9]` indexed `(dx+1)*3+(dz+1)`, and biome climates a flat table by id (`climate_table`). `--mesh-hash` is unchanged; `--cpu-bench mesh`, two runs each, base then head: caves 1.16 to 1.13 ms, foliage 1.16 to 1.12 ms, glass 1.90 to 1.80 ms, flat foliage 826 to 780 us, plains and ocean within 1% (2-5% faster where it moved). (5) *Preview round trip* (`pomme-singleplayer/src/terrain.rs`): a direct palette conversion was written and tested equal to the wire round trip, but measured 14 us a section against 1-4 us for the round trip (steel's writer packs whole words), so it was reverted.

## CPU work

- **Steadier chunk loading** (2026-12-18): mesh workers (and distant terrain's)
  run as Linux `SCHED_BATCH` threads at nice 5, which the kernel never lets
  preempt a normal thread when they wake (waking them had held the main
  thread up to 4.8 ms while flying); a publish wakes only as many workers as
  it has jobs. The per-frame scan for mesh work reads the workers' claims
  only for dirty columns, and the translucent resort check keeps its
  sections in flat lists and looks only along the camera's path
  (`translucent_sort::Reach`). Flying 7,230 -> 7,490 fps, 1% low 1,870 ->
  1,900; the slow-frame log shows `rescan/*` and `publish/*` parts.

- **Performance cores on hybrid CPUs** (2026-12-18, `eternal-core/src/cores.rs`):
  on Linux, when the kernel lists performance cores
  (`/sys/devices/cpu_core/cpus`, Intel's P-cores), the game starts on them
  first thing in `main`, so its threads stay there; the scheduler kept
  moving the main thread onto E-cores. Background workers that lower their
  priority (meshers, distant terrain) and the built-in server go back to
  every core, and pools are sized from every core
  (`cores::available_parallelism`). With the game on Wayland: busy lobby
  1,090 -> 2,190 fps (1% low 275 -> 1,400), flying 7,200 -> 7,610 (1% low
  1,600 -> 2,020), singleplayer level with a better 1% low. The log says "Kept on the CPU's performance cores".
  `ETERNAL_PERF_OFF=core_pin` turns it off. Windows and non-hybrid CPUs:
  nothing changes.

- **Efficiency pass** (2026-12-13):
  - Release builds use thin LTO with one codegen unit (root `Cargo.toml`),
    as SteelMC's own profile does.
  - On Linux, chunk-mesher and distant-terrain threads run at nice 5, the
    way Windows already ran the meshers below normal, so a load burst
    yields to the render thread (`mesher::lower_current_thread_priority`).
  - The face sort is a counting sort through per-thread scratch with no
    square root, and each mesh sink reuses its draw-order buffer.
  - The 26.4 translation samples a section's 64 noise-cell biomes straight
    from the packed container instead of unpacking all 4096.
  - Per frame: one shared default `KeyBindings` for text formatting (signs
    and tooltips built a 55-entry map per line), a member→team index on the
    scoreboard instead of scanning every team per name tag, cached sort
    keys for the sidebar and tab list, name tags filtered by distance
    before their names are formatted, push checks that test boxes before
    teams, worn heads re-requested four times a second, the mesh rescan
    skipped on frames with nothing to schedule (`MeshColumns::idle`), and
    the F3 screen's VRAM and refresh rate asked twice a second.
  - `perf/uncapped` (VSync and the frame limit off through the harness's
    new `vsync` and `max_framerate` options) times settled terrain, a jump
    into unloaded land, and that land settled. Run it on an optimized build
    with `INGAME_TEST_NOBUILD`; harness builds play offline even optimized.
  - Second round, per-frame work in what's drawn: banner patterns and pot
    sherds decode once per block entity (`StoredBlockEntity::banner_layers`,
    `pot_patterns`); dropped items keep their geometry and a shared name
    per model and skip the model lookups when out of view (unless a shader
    pack's shadow pass may need them); hotbar and inventory icons resolve
    their item model and tints once per stack, holder and team
    (`renderer::gui_icon_cache`, so stacks and holders now derive `Hash`);
    the mob renderer keeps its instance list and part-transform buffers
    between frames; and moving pistons and falling blocks mesh once a game
    tick and are shifted into place each frame (`MovingMeshCache`).

- **Lighting, water and menus, faster** (2026-12-13): a sea's water that shows no face skips its tint, heights and light (an ocean column meshes in 0.85 ms, was 3.6). A section whose translucent quads all lie flat in one plane (a calm sea's surface) is never re-sorted (`order_free` in `translucent_sort.rs`); it used to re-mesh for each block the camera moved. The light engine's maps use their own quick hash (`world/light/fast_hash.rs`), and a one-block section finds its sky sources from its edges: chunk-load light takes 10–28 µs a column, was 30–57 (`--cpu-bench light`). Smooth lighting reads each neighbour's state once. Options, server list and profile saves go through a writer thread (`ui/menu/disk_writer.rs`, flushed at exit); the Profiles tab no longer reads its files every frame, and the server list no longer copies every favicon every frame. Nothing looks different: the mesh hash is unchanged, and tests compare old and new light, sources and ambient occlusion on random worlds. Still on the main thread: the world list's region scan, the resource pack folder rescan, the keyring read on the account screen.

- **Menus never block the frame** (`ui/menu/bg_load.rs`): the Singleplayer world scan, the account keyring read and a pre-read of the resource pack folder run on a worker thread, polled each frame; the world list shows "Loading..." meanwhile, and an empty result still goes to Create New World. The resource pack catalog's disk work runs on the worker too (`FolderScan::run` in `resources/packs/sources/folder.rs` reads every `pack.mcmeta` into plain data), and the main thread only builds the packs from it: 300 packs cost about 0.09 ms on the main thread instead of about 2 ms warm, far more cold. The favicon/face atlas swap retires the old texture instead of waiting for the GPU to go idle. The camera keeps its frustum planes and view-effect matrix while their inputs don't change, and third-person camera rays read each cell once and stop at the nearest hit so far.

- **Light engine lookups** (2026-12-16, `eternal-world/src/light/storage.rs`, `world.rs`): the engine's section layers sit in a slab found through the hash map, with the last section looked up cached, so a propagation step inside one section skips the hash; `set_stored_level` skips re-inserting the section it last marked changed or affected (a position off its section's edges reaches only that section); a block lookup reads through the chunk cache's own handle instead of cloning it. `--cpu-bench light`: a torch placed and broken 230 to 153 µs, glowstone 282 to 188, a roof over the sky 3.07 to 2.26; a join's 49-column light load 7 to 14% faster (plains 1.41 to 1.30 ms, caves 0.63 to 0.55). Light is unchanged: the engine's tests compare it with the old results on random worlds. A Starlight-style rewrite was not done: the client takes chunk light from the server, so it relights only block edits, and a join's light is already about 26 µs a column on the light thread.

- **Faster visibility walk, glyph lookups, hashed maps** (`renderer/chunk/occlusion_graph.rs` `SectionVis`/`WalkGrid::mask_at`, `ui/font.rs`, `world::light::fast_hash` made `pub(crate)`, `world/chunk.rs`, `translucent_sort.rs`, `entity_renderer.rs`): the cave-culling walk finds each column's visibility sets with one fast-hash lookup per column instead of a SipHash lookup per section (cpu-bench: rd8 1.64 → 0.99 ms, rd32 ~45 → 30 ms, rd12/16 neutral; a unit test checks it against a plain HashMap walk on random graphs). `GlyphMap::glyph_in`, hit for every character drawn or measured, checks an ASCII table first. Chunk light data, translucent sorts, entity mobs and player skins use the fast hasher.

- **Posing threads no longer queue on two locks; item instances streamed** (2026-12-18, `eternal-models/src/rig.rs` `program`, `optifine_entity/rot.rs` `rot_y_radians`, `eternal-render/.../item_entity.rs` `FrameArena::streamed`): every entity the eight posing threads pose looked up its rig program and its continuous yaw under one process-wide mutex each, and in a busy hub they spent about a tenth of their time waiting on each other (`lock_contended` under both in samply). The program cache is read-locked now (a write lock only to compile a new model's), and the yaw map is split over 64 locks by entity id. `perf/eternal_lobby_heavy`, four interleaved pairs: 2,234 to 2,366 fps, 1% low 1,392 to 1,483, CPU 0.44 to 0.41 ms. Item instances (132 bytes each) were copied one `memcpy` at a time into write-combined video memory; they go through `LineWriter` into cached system memory as entity instances do. That took item drawing from 4.4% to 2.9% of the main thread's samples, but the frame rate didn't move over seven pairs (the main thread there waits for the posing threads, so its own savings don't shorten the frame); kept for main-thread-bound CPUs.
  - Then the rig program comes from a per-thread cache, lent by reference (`rig::with_program`; a freed model drops its entry and bumps a generation that empties every thread's cache), and `rot_y` is worked out only for mobs a pack animates (`PoseInputs::with_rot_y`; no vanilla rig reads it). Even uncontended, the read lock and the program's reference count were counters all eight threads bumped for every mob. Four pairs: 2,235 to 2,310 fps, CPU 0.44 to 0.42 ms.

## Memory

- **Memory** (2026-12-13): a light section of one level keeps the level
  alone, not 2 KiB of it; the title panorama's textures are freed in game
  and rebuilt on return; GPU memory blocks start at 32 MB (16 MB for host
  memory) and grow to 256/64 MB instead of starting large. At render
  distance 8, RAM fell from 402 to 353 MB, VRAM from 554 to 527 MB and
  host-visible GPU memory from 67 to 18 MB. `ETERNAL_GPU_REPORT=<file>`
  writes the allocator's report; test `perf/memory`.

- **Memory: oversized maps given back** (`shrink.rs`, one-line `// Eternal:` calls where a column unloads): maps, sets and queues over 6× larger than their contents shrink to 2× headroom (only from 256 capacity up): the light engine, light thread and storage, block-entity maps, translucent sort, occlusion walker and `Game::unload_chunk`'s per-column maps. A render distance 12 → 32 → 12 cycle ends about 12–14 MB lower. Uniform light layers and sections already share one allocation; chat history was already capped at 100.

- **Chunk arena size** (`renderer/chunk/buffer.rs`): vertex arenas are 64 MB (were 128) and compact at 90% fill (was 80%), so render distance 12 holds 192 MB of arenas instead of 256 MB, and VRAM there fell from 658 to 565 MB (peak at 32: 1.44 → 1.38 GB). The arena log lines show vertices in use. (The 2026-12-15 shared vertex made them 80 MB; see "Switching without remeshing" in [shaderpacks.md](shaderpacks.md).) Test: `perf/memory_wide` (12 → 32 → 12 with teleports, for memory sampling).
  - 2026-12-18: arenas are 28 MiB (2M vertices). Render distance 12 needs 46–55 MiB, right at the 56 MiB arena's edge, so a second arena was made and compacted away every few seconds, each round allocating and copying up to 56 MiB mid-play. Compaction now also waits for a quarter of an arena of headroom (`COMPACT_FILL` 0.75) and backs off 10 s of real time, not 600 frames (0.15 s at 4,000 fps).

- **Memory: idle staging, sound cache, heightmaps, uniform sections, GPUI off** (`renderer/chunk/buffer.rs`, `audio/pcm_cache.rs`, `world/chunk.rs` `HeightmapKind::is_read`, `pomme-protocol/src/section.rs`, `pomme-client/Cargo.toml`): chunk staging slots (4 × 12 MB) drop to 1 MB after 8 s without uploads and regrow before a batch needs them; decoded sounds live in a 48 MB LRU that never evicts a buffer a source still plays; only the two heightmaps the client reads (`MotionBlocking`, `MotionBlockingNoLeaves`) are kept; a list-palette container checks every 16 changing edits whether it became uniform and drops to a single value (2 KB a section); GPUI (`eternal-ui`), which no screen uses, is an optional cargo feature, off by default.

- **Chunk grid leak fixed** (`world/chunk.rs` `ChunkGrid::remove`; an upstream bug worth sending back): `remove` only freed a column still in range of the view center, but on a teleport the server moves the center first and then forgets the old columns, so those columns' chunk data stayed alive until another column happened to map to the same slot of the 257×257 grid. Now a slot is emptied whenever it holds exactly that column. Live 2048-byte section storages in `perf/memory_wide` went from growing 5k → 69k to following what is loaded (5.7k at the end); RssAnon peaks at ~450 MB at render distance 32 and ends ~340 MB after the 12 → 32 → 12 cycle.
