# Resource packs

How resource packs are found, loaded, remembered and reloaded, server packs,
the Modrinth browser, and the OptiFine- and mod-style pack features drawn by
our own code (connected textures, Better Grass, custom animations, TTF
fonts, core shaders). Crate: `eternal-resources`; the atlas is in
`eternal-terrain`. Item-model features (CIT, composite models) are in
[items.md](items.md), entity features (ETF, CEM) in [entities.md](entities.md).

## Pack list and loading

- **Resource pack folders**: a folder in `resourcepacks/` with no
  `pack.mcmeta` holds packs (up to three levels deep). Resource Packs lists
  each folder as a header you click to open; a search opens them all.

- **Resource Packs, easier to read**: solid dark panels with full-size
  descriptions, over a darker background.

- **Enabled resource packs survive restarts** (`ui/menu/pack_memory.rs`; `restore_resource_packs`/`remember_resource_packs` in `app/core.rs`, hooked in `configure_resources` and `complete_resource_selection`; a `resource_packs` field in the options): upstream kept the selection only as process-local `PackId`s, so every launch started with all packs disabled. The enabled packs (not server packs) are saved by location id (`file/<name>`), low to high, as vanilla's `resourcePacks` option does, and enabled again at startup at their default edge; a missing one is logged and skipped (and dropped at the next save). The in-game harness takes a script-level `options_json`, the options file a script starts with. Tests: `ui/eternal_pack_memory`, 2 unit tests.

- **Resource reloads off the main thread** (`renderer/async_reload.rs`): toggling a pack or a server pack arriving builds the block models and atlas on a worker while the game keeps drawing; the longest one-frame stall in the test pack went from about 580 to 335 ms (language, audio and the GPU swap are still on the main thread). Eternal (2026-12-16): the swap logs each step (`Assets reloaded: ... ms, atlas ..., fonts ...`), and went from 428 to about 200 ms in `blocks/eternal_custom_anim`: the title panorama waits for the title screen while a world is shown (78 ms), the Bedrock title and client logo are cached by their bytes (45 ms), the three unifont archives are cached parsed (40 ms), and the GUI sprites decode in parallel. Left: entity textures (~50 ms), the block atlas upload (~40), fonts (~40) and the GUI sprite atlas (~30). A server pack's `SuccessfullyLoaded` goes out only after the swap, and packets wait until then (keepalives keep flowing). Skin, font and shader-pack changes retire old GPU resources through `util::Retired` instead of waiting for the GPU to idle. Shader-pack programs compile on a worker; the world draws without the pack (sky only) until they're ready.

- **Mip chains on every core** (`renderer/chunk/atlas.rs` `draw_levels_in_bands`, formerly `build_mip_chain`): each sprite's mips and animation frames are built with rayon and copied in sprite order, so the atlas bytes are unchanged (test `mip_chain_bytes_do_not_depend_on_threads` against the old sequential build). The main-thread atlas step on a reload went from ~70 to ~21 ms with vanilla textures and from ~400–480 to ~100–190 ms with a 64x pack. Sprite decode was already parallel and the block cache parses in 1.3 ms, so they stay; model baking (60–130 ms) shares a cache and stays sequential. Cold start is ~0.9 s.

- **Atlas levels drawn in bands** (`renderer/chunk/atlas.rs` `draw_levels_in_bands`, `util.rs` `LevelBands`), Eternal 2026-12-18: no atlas level is held whole in RAM. Each band of level-0 rows (about 48 MiB) is drawn with every level's matching rows from each sprite's own mips and uploaded through one staging buffer; a sprite's mips live only while bands cross it. A 16384² server-pack atlas (MineTanki) no longer needs a 1 GiB level-0 image plus about 340 MB of lower levels. Level 0's copy now runs while uploading instead of on the build worker. Test: `built_atlas_levels_drawn_in_bands_match_the_whole_levels` against the whole-level reference.

## Server resource packs

- **Protected pack zips** (`resources/pack_resources/zip_repair.rs`): some servers ship packs whose zip end record claims a multi-disk archive with no entries, with zeroed local headers and bogus CRCs and sizes. Vanilla's Java reader trusts only the central directory, so it loads them; when the `zip` crate refuses one, a clean copy is rebuilt beside it from the directory (`<pack>.eternal-repaired.zip`) and opened instead.

### Server resource packs: vanilla's download headers

Pack downloads send vanilla's `User-Agent: Minecraft Java/<version>` and
`X-Minecraft-Username`, `-UUID`, `-Version`, `-Version-ID` and
`-Pack-Format` (`PackHeaders` in `resources/packs/download.rs`). Without
them Wynncraft's pack host answered 403 Forbidden.

## Modrinth browser

- **Modrinth browser** (`modrinth/`, `ui/menu/modrinth/`; Resourcify's idea, our own code, Modrinth only): "Browse Modrinth" on the resource pack screen and "Browse Modrinth Shaders..." on the Shaders tab open an in-game browser with search, sort, category and version filters, a project page (markdown description, gallery, versions), one-click install, and Installed/Update badges from one `version_files/update` call over the local packs' sha1s; an update keeps the pack enabled. Downloads come only from cdn.modrinth.com over https, are capped at 500 MB, checked against the API's hash in a `.part` file and then renamed into the pack folder; all network and disk work runs on workers, and requests carry only `EternalClient/<version>`. `ETERNAL_MODRINTH_API` or the harness option `modrinth_api` points it elsewhere (`fixture` starts a local stand-in). Not done: dependencies, a full-size gallery viewer, "update all". Test: `ui/eternal_modrinth_browser`.

## OptiFine and mod-style pack features

- **Connected Textures** (Settings > Quality, on by default; `renderer/chunk/ctm/`): resource packs' OptiFine-format connected textures (`assets/<ns>/optifine/ctm/**/*.properties`): ctm, ctm_compact, horizontal, vertical, horizontal+vertical, vertical+horizontal, top, random, repeat and fixed, with matchTiles, matchBlocks, connect, faces, heights and weight. Overlays (`overlay`, `overlay_ctm`, `overlay_random`, `overlay_repeat`, `overlay_fixed`) draw an extra quad where a neighbour in the face plane matches `connectTiles`/`connectBlocks`, with `layer`, `tintIndex`/`tintBlock`, faces, heights and biomes (`ctm/overlay.rs`, `renderer/chunk/mesher/ctm_extras.rs`); `biomes=` is checked against the registry's biome names; the 17-tile `overlay` layout follows OptiFine's published overlay template (single edges, edge pairs and triples, all four, lone corners; opposite pairs take two tiles; a corner tile only when neither adjacent edge is set, which is our reading); `innerSeams` is read, but its exact meaning isn't documented, so ours may be inverted. Emissive Textures (Video Settings > Quality, on): `optifine/emissive.properties` `suffix.emissive` gives a block sprite `x` with an `x_e` sprite an extra full-bright quad (`ctm/emissive.rs`); items and entities not yet. Test: `blocks/eternal_ctm_overlay`. Tiles go into the block atlas, and the mesher's per-face lookup uses tables built per block state. **Connected Glass** (on by default): glass, stained glass and tinted glass join up, using 47 tiles made at load from the loaded glass texture (no Mojang art shipped), so the frame only runs around the outside; a pack's own rule wins. Panes join too: a wall's outer ends show the frame, and stacked panes drop the edge strips between them, so no line shows across a tall wall. Panes and iron bars now hide the faces where they meet, as vanilla does. Meshing glass costs about the same with it on as off (neighbours are read once per block). Tests: `blocks/eternal_connected_glass`, `blocks/eternal_connected_textures` (pack `eternal_ctm`); bench `mesh/glass` vs `mesh/glass_unconnected`.

- **Better Grass** (LambdaBetterGrass-style, our own code; `renderer/chunk/better_grass.rs`, one-line hooks in `mesher.rs`, `atlas.rs`, `chunk/mod.rs`): grass, mycelium, podzol, dirt path and nylium show their top texture on a side face where the same block lies diagonally below (Fancy) or on every side (Fast); snowy grass sides turn to snow beside snow; plants beside a snow layer or block get a flat snow layer in their cell. Honours `optifine/bettergrass.properties` (switches and `texture.*` overrides already in the atlas). A per-face texture substitution with a per-state flag table, so other blocks pay one lookup. Video Settings > Better Grass Off/Fast/Fancy (default Fancy; harness option `better_grass`). Test: `blocks/eternal_better_grass`.

- **Custom animations** (Animatica-style, our own code; `renderer/custom_anim/`): OptiFine's `optifine/anim/**/*.properties` (`from`, `to`, `x`, `y`, `w`, `h`, `tile.N`, `duration.N`, `interpolate`, `skip`, `speed`). Block-atlas targets copy the frame into the sprite's atlas rectangle each tick, with mips; entity and other standalone textures loaded through `load_entity_texture`/`load_asset_texture` update in place. They stop on resource reload. Video Settings > Custom Animations (on by default). Test: `blocks/eternal_custom_anim` (pack `eternal_anim`).

- **TTF fonts in pure Rust, more item-model cases** (`ui/font.rs`, `world/block/item_model.rs`): resource packs' TTF font providers rasterize with `ab_glyph` (no FreeType, no feature flag; the `ttf-fonts` feature and `freetype-rs` are gone), following vanilla's `TrueTypeGlyphProvider` size, oversample, shift and skip, unhinted. The item-model combination cap is 8192 (was 256), so a definition with hundreds of `custom_model_data` cases (servers' GUI icons) draws each case's own model. Tests: `ui/eternal_ttf_font` (pack `eternal_ttf_font`, Montserrat, OFL), `items/custom_item_models`.

## Resource packs' core shaders (MineTanki) (2026-12-16)

Vanilla draws everything through `minecraft:shaders/core/*` programs, and a
resource pack may replace them. Server packs use that to lay out a HUD or
reshape the world; MineTanki (Minehut) replaces `text`, `gui`,
`position_tex_color`, `item` and `rendertype_lines`. Eternal now runs a pack's
replacement of the first four, compiled for Vulkan
(`eternal-shaderpack/src/core_shader.rs`: imports, defines, vanilla's uniform
blocks pinned to set 2, an adapter feeding the pack's attributes from our
vertices, OpenGL clip space turned into Vulkan's). Nothing changes without
such a pack: each program is only used when a pack above vanilla supplies
it, and one that fails to compile is logged and left to our own drawing.

- **GUI** (`eternal-render/.../pipelines/core_gui.rs`): the overlay's MC-font
  glyphs, plain fills and sprites go through `text` (and `IS_GRAYSCALE` for
  TTF pages), `gui` and `position_tex_color` in vanilla's vertex order and
  units, with vanilla's GUI `ProjMat`/`ModelViewMat`, and the camera's block
  and offset in `Globals`. Runs keep their place between the overlay's own
  draws.
- **World items** (`core_item.rs`): item meshes and their instances go
  through `item`, the adapter rebuilding vanilla's vertex (camera-relative
  `Position`, the tint as `Color`, packed light as `UV2`, world `Normal`,
  each quad's corner as `gl_VertexIndex & 3`) with the world's view,
  projection, fog and light directions, vanilla's overlay texture as
  `Sampler1` and the lightmap as `Sampler2`. Heads with their own skin, the
  glint and glowing outlines keep our drawing.
- **Held items** (`held_item.rs`): the first-person hand's items go through
  their own copy of the `item` program, in the hand's space as vanilla
  draws them: the eye at the origin, the view bob as `ModelViewMat`, the
  hand's projection (`hand::gl_projection`) as `ProjMat`, the world's fog,
  light and camera block otherwise.
- **`rendertype_lines`** is not run: its one effect in MineTanki, no outline
  for the block the camera is inside, is done natively when a pack overrides
  that program.

Not covered: everything vanilla draws with other core programs (terrain,
entities, particles). Tests: `packs/eternal_core_text_minetanki` and
`packs/eternal_core_item_minetanki`, with the server's pack as the git-ignored
fixture `MineTanki_test.zip`. What MineTanki does with them only shows on its
server.

- **Modrinth: dependencies and Update All** (`modrinth/state.rs` `install_dependencies`, `update_all`): installing a pack also downloads its version's required dependencies (the version named, else the newest for this game version), skipping any already in the folder; one that fails is logged and the pack still installs. When the update check finds newer versions, an "Update All (N)" button beside Done updates each, replacing its old file.
