# Crates and layout

Where the code lives. [AGENTS.md](../../AGENTS.md) has the crate table by
layer; this file has the history of the 2026-12-15 crate split, crate by
crate, and what moved where.

Paths in these docs were mostly written before the splits and are relative to
the crate that held them then, so search for the file name. Paths that name `src/shaderpack/...` now
mean `eternal-shaderpack/src/...`.

## Layout

| Path | What it is |
| --- | --- |
| `eternal-launcher/` | The GPUI launcher. It is a Cargo workspace of its own, because GPUI's freetype clashes with the client's. |
| `eternal-net/src/translate/v777.rs` | The last step of every translation: 26.3's layouts lifted to native 26.4's. |
| `pomme-client/src/net/session_keys.rs` | 26.4's login key exchange. |
| `eternal-plugin-api/` | The crate plugins build against: the C ABI and the safe `Plugin` trait. |
| `pomme-client/src/plugins.rs` | The plugin loader, and the game's side of the ABI. |
| `plugins/example-hud/` | The example plugin. |
| `pomme-client/src/ui/eternal_debug.rs` | The F3 screen's cards. |
| `packaging/eternal/` | The desktop entry and icon. |

## Client-core split (2026-12-16)

`eternal-client-core` (103k lines) became four crates. Each moved module's
`crate::` paths were rewritten to the crate that defines them, and so were
the paths in `pomme-client` and the rest of client-core: code now says
`eternal_net_client::net::...` or `eternal_game::player::...` instead of
going through crate-root aliases (`~/.cache/eternal-dev/helpers/`
`move_crate.py` and `canon_paths.py` did it mechanically).

- **`eternal-client-services`**: `account`, `update`, `dirs`, `discord`,
  `logging`, `crash_report`, `display_mode`, `lang_names`,
  `server_plugins`, `disk_writer`. Its `test-util` feature makes the
  background writer write at once, for unit tests that read a file back.
- **`eternal-input`**: `input/`, `zoom`, `chat_component`. Touch reads the
  hotbar's position through `input::touch::set_hotbar_hit_test`, which
  `pomme-client` sets to the HUD's own (Raised-aware) hit test; vanilla's
  geometry is the fallback.
- **`eternal-net-client`**: `net/` and `voice/`. Before the move, the last
  remote server's name (`net::connection::last_server`, read by the F3
  network card and InvMove's Hypixel check), the font size and the
  container label colour (`eternal_text::text`) moved below the UI.
- **`eternal-client-core`** keeps the UI: menus, Settings, HUD, chat,
  containers, friends, plugins, singleplayer and local servers (76k lines).

## Crate split (2026-12-15)

`pomme-client` was one ~350k-line crate, so any edit recompiled all of it.
Self-contained parts move into their own workspace crates, re-exported at
their old paths so callers don't change:

- **`eternal-shaderpack`**: was `pomme-client/src/shaderpack/` (loading,
  options, directives, `block.properties` parsing, the GLSL translation and
  SPIR-V compile). `crate::shaderpack::*` re-exports it; only
  `shaderpack/block_ids.rs` (ids applied to this client's block states via
  `BlockIds::matcher`) stays in the client. Test helper
  `ShaderPack::for_test` is behind its `test-util` feature (a
  dev-dependency of the client). `just shaderpack-corpus` now runs in it.
  The pack prelude `include!`s the client's
  `renderer/chunk/packing_consts.rs`, still the one copy of the vertex
  layout.
- **`eternal-image`**: image decoding that loads PNGs with broken
  checksums as vanilla does (`load_image_bytes`,
  `png_size_ignoring_checksums`), shared by the client (`assets.rs`
  re-exports it) and shader packs.

- **`eternal-rhi`**: was `pomme-client/src/renderer/rhi/` (the Vulkan
  layer: device, swapchain, pipelines, buffers, textures, pipeline cache,
  GPU profiling) plus `renderer/vsync_mode.rs`; `crate::renderer::rhi` and
  `crate::renderer::vsync_mode` re-export it. `MAX_FRAMES_IN_FLIGHT` and
  `vendor_name` moved with it; `rhi::vertex_buffer!` is `#[macro_export]`.
  Its own `build.rs` sets `mobile` and `vulkan_loaded` as the client's does,
  and the client's `test-harness` feature turns on its `test-harness`
  (allocation reports).

- **`eternal-http`**: was `net/http.rs` (every HTTP client; Android's own
  CA store); `crate::net::http` re-exports it.
- **`eternal-modrinth`**: was `pomme-client/src/modrinth/` (search,
  versions, downloads, installs, the local fixture server);
  `crate::modrinth` re-exports it. Its `test-harness` feature (the fixture
  server) follows the client's; `test-util` (`zip_bytes`, `BASE_LOCK`) is
  for the client's unit tests.

- **`eternal-resources`**: was `pomme-client/src/resources/` (resource and
  data packs: sources, metadata, filters, overlays, the vanilla and
  embedded assets, resource lookup); `crate::resources` re-exports it and
  `resources::resource_id!` is `#[macro_export]`. The embedded icon and
  fonts are still `include_bytes!` from `pomme-client/assets` and
  `eternal-resources/fonts`. Test helpers (`test_dir`, `test_pack`,
  `::test` constructors) are behind its `test-util` feature.

- **`eternal-core`**: dependency-free basics: `entity/components.rs`
  (`Position` and friends; `crate::entity::components` re-exports it),
  `shrink.rs` and the platform-free half of `util.rs` (Java maths,
  `JavaRandom`, `parallel_map`, `write_atomic`, `try_recv_live`,
  `slowest_mean`); the client's `util.rs` keeps `open_url`, the Android app
  handle and `exclude_from_backup`, and re-exports the rest.
  Also `attribute.rs`, `mob_effect.rs` and `version.rs` (its `test-harness`
  feature, for effect names, follows the client's).

- **`eternal-audio`**: was `pomme-client/src/audio/` (OpenAL output,
  decoding, the sound index, PCM cache, voice playback and capture);
  `crate::audio` re-exports it. The OpenAL embedding (`POMME_EMBED_OPENAL`)
  moved from the client's `build.rs` to its own. `test-harness` follows
  the client's; `test-util` (`AudioEngine::silent`) is for the client's
  unit tests. The client's `test_util` (temp dirs, fixture resource
  managers) now lives in `eternal-resources::test_util`.

- **`eternal-world`**: the world core: `position.rs`,
  `physics/block_shape.rs` (`crate::physics::block_shape`) and the block
  state core of `world/block` (`mod.rs` with `BlockStateData`,
  `block_state_table.rs`, `condition.rs`, `sound.rs`, `chest_items.rs`,
  `render_props.rs`, `data/`, `block_sounds.json`). `Direction` and
  `CardinalLighting` moved out of `model.rs` (re-exported there), and the
  block-entity name checks (`rendered_kind`, `skull_kind`, `SkullKind`,
  `hides_block_model`) into `block::entity_kinds`, so render properties
  need no renderer. The block-data deflate step moved from the client's
  `build.rs` to its own. `BlockStateData`'s fields are public now (the
  client's block files read them as a child module did). Model baking,
  item models, CIT, the session registry and fluid flow stay in the
  client's `world/block`, which glob re-exports the core.
  Since also `world/chunk.rs` (+ `chunk/mirror.rs`), `world/light/` and
  `world/chunk_reader.rs`. `ChunkStore<E = ()>` carries a per-column extra
  (`ColumnExtra`, dropped with the column); the client's
  `world/chunk.rs` names `ChunkStore = ChunkStore<BlockEntities>` and
  `ChunkMirror = ChunkMirror<BlockEntities>`, so `store.block_entities`
  reads as before. Code in the crate that takes a store is generic over
  `E`; its own tests name `ChunkStore::<()>`.
- **`eternal-models`**: the vanilla entity and block-entity models,
  `renderer/entity_model.rs` (+ `entity_model/`), `block_entity_model.rs`
  and `block_entity_model_more.rs`, re-exported at `crate::renderer::*`.
  What they borrowed moved down: `mth_sin`/`mth_cos` (vanilla's sine
  table), `wrap_degrees`, `unorm_to_u16`/`pack_uv` into `eternal_core::util`;
  `FlightSample`, `is_raft`, `is_chest_boat` and `PlayerModelPart` into
  `eternal_models::entity_model` (re-exported where they were).
  Since also `renderer/optifine_entity/` (CEM models, `.jpm` animation,
  random/emissive texture rules) as `eternal_models::optifine_entity`; the
  client keeps `living.rs` (the random-texture choice, which reads the
  game's live state) in its own `renderer/optifine_entity/mod.rs`, which
  glob re-exports the rest. `assets.rs` moved to `eternal_resources::assets`.
- **`eternal-net`**: protocol-side code with no client state:
  `net/translate/` (older servers' wire to and from 26.4) and
  `net/commands.rs` (the command tree; its test nodes are
  `commands::test_nodes` behind `test-util`). `MAX_SLOT_DISPLAY_DEPTH`
  moved with translation (`recipe.rs` re-exports it); the entity-kind
  groups translation tests (`is_display`, `is_minecart`, `MINECART_KINDS`,
  `is_arrow`, `is_item_frame`) moved to `eternal_core::entity_kinds`. The
  click-hash check against vanilla stays a client test
  (`net/item_hash_vanilla_tests.rs`), since it hashes with the client's
  item codec.
- **`eternal-bake`**: model baking, was the client's `world/block/`
  `model.rs`, `render_assets.rs`, `item_model.rs`, `special_items.rs`,
  `cit.rs` and `json_bundle.rs`, plus `Colormap` from the chunk mesher. To
  free it: the compass item model's view (`set_compass_view`,
  `compass_angle`) went to `eternal_world::compass`; the block-entity name
  tables (`is_block_entity_block`, `is_invisible_block`, `DYE_COLOR_NAMES`)
  and the dye tints (`DYE_COLOR_RGBA`, `dye_color_tint`) to
  `eternal_world::block::entity_kinds`; the PNG loaders and the texture size
  limit to `eternal_resources::png`; `pottery_pattern` into `model.rs`. The
  custom item texture rules read a name's plain text through a hook
  (`cit::set_plain_text`), which the client sets at start to its translated
  text; without it, translation keys stay as they are. The client re-exports
  every moved item at its old path.
- **`eternal-terrain`**: terrain rendering, was the client's `renderer/`
  `chunk/` (atlas, meshing, chunk buffers, connected textures), `distant/`,
  `custom_anim/`, `util.rs` and `packing.rs`, which reference each other.
  It compiles its own three compute shaders (`cull.comp`,
  `water_order.comp`, `distant_scatter.comp`, now in
  `eternal-terrain/shaders/`); the client's build script and the shader
  pack crate read the terrain's packing and distant-terrain constants from
  there. To free it: `fluid_flow` went to `eternal_world::block`,
  `apply_palette` to `chunk::paletted`, and `DEFAULT_CHUNK_FADE_MS` to
  `chunk::buffer` (the options menu checks its own default against it at
  compile time). The atlas packs the particles' sprites through a hook
  (`chunk::atlas::set_extra_sprites`) the client sets at start. The mesher,
  `WorldLight` and distant terrain's `capture` are generic over the chunk
  store's column data; the client's `world::chunk::WorldLight` is the
  terrain's over its block entities.

## Crate split: the UI and network layer (2026-12-15)

**`eternal-client-core`** holds what was most of the rest of `pomme-client`:
`ui/` (menus, HUD, chat, toasts, dialogs), `net/` (the connection and every
packet decoder), `voice/`, `world/` (the client's re-export plus block-entity
rendering), zoom, plugins, accounts, updates, online presence, Discord, crash
reports, logging, the integrated-server glue and the key bindings (`input/`:
actions, inputs, the binding table, control options, touch layout). The client
re-exports each at its old path (`use eternal_client_core::ui;`).

To free it, these stayed in or moved to the client, since they need the whole
app: `app/pack_options.rs` (applying the resource pack screen's choices, and
the Modrinth browser's pack re-enable), `app/plugin_hooks.rs::player_info`, the
live `InputState` (the UI reads it through `input::InputQuery`, which
`InputState` implements), and `args::wants_update` (`update::enabled` takes a
plain flag). Moved down: `DisplayMode` (`display_mode.rs`), the equipment-break
slot (`net::entity_wire::slot_for_event`), the chat trust tag
(`net::chat::accepted_player_chat_tag`), the harness's button notes
(`ui::harness_buttons`), and the chat options, skin options, chat tags,
advancements, boss bar ops and dialog registry the server sets (to
`eternal-game`: `client_options`, `chat`, `advancement`, `boss_bar`, `dialog`).

`pomme-client` is now the app itself, about 34k of ~350k lines: the main loop
and its phases (`app/`), the test harness, the CPU benchmarks, the launch
arguments and startup.
