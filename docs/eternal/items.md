# Items and item models

How items draw (in hand, dropped, in frames and in the GUI), maps and item
frames, and resource packs' item models: composite and on-demand models and
OptiFine custom item textures. Baking is in `eternal-bake`; drawing in
`eternal-render`.

## Drawing items

- **Chest items**: trapped, ender and copper chest items (every weathering
  stage, waxed or not) drew nothing in hand, in the hotbar and inventory,
  dropped, or as a falling block or block display. Pomme baked one chest
  item mesh, in the normal texture. Now every chest item gets the mesh in
  the texture its item definition names, Christmas included
  (`world/block/chest_items.rs`, hooked in `world/block/model.rs`; the block
  model in `Renderer::block_model`). Placed chests already drew right.
  Tests: `chest_items` unit tests, `blocks/chest_variants`.

- **Special-model items drawn** (`world/block/special_items.rs`, hooks in `world/block/model.rs` and `item_model.rs`): shulker boxes (all 17 colours, the definition's texture and openness), banners (base colour; pattern layers not yet), the conduit and copper golem statues now draw in the inventory, the hand and on the ground. Upstream never baked a mesh for them, so they were invisible. An unknown special type draws nothing instead of failing its whole definition. Test: `items/eternal_shulker_icons`.

- **Enchantment glint**: Pomme drew none. Items with foil (enchanted, or
  with `enchantment_glint_override`) get vanilla's second pass of
  `misc/enchanted_glint_item`: added in colour, scrolling and turned 10°,
  only where the item itself drew (depth test equal). It covers held items,
  dropped items, item frames and displays, worn heads and GUI icons, which
  re-bake each frame while they glint (`renderer/pipelines/item_glint.rs`,
  `item_glint.frag`). Test: `items/glint`.

- **Heads**: a mob or armor stand wearing a head or any item on its head
  now draws it (vanilla's `CustomHeadLayer`, `head_item_pose` in
  `entity_renderer.rs`). Player heads with a skin (minions, pets, heads from
  a server's textures) are drawn with that skin when held, worn, dropped or
  placed in an item frame, not only in the GUI. Test: `items/head_textures`.

- **Item names**: a held item's name over the hotbar was italic for every
  custom name, even one that turns italic off (as most servers' do). The
  italic default now gives way to the name's own style.

## Maps and item frames

- **Maps** (`world/map.rs`, `net/map_wire.rs`, `renderer/pipelines/map.rs`,
  `held_map.rs`): Pomme ignored the server's map data, so a held map was
  just the item. Maps now draw as vanilla's do: held in both hands when the
  other hand is empty (tilting with your pitch, arms in their sleeves), in
  one hand beside the other's item, and in item frames and glow item
  frames, which switch to their map model (glow frames at full light).
  Decorations (players, banners, structure markers) draw on top, only the
  frame-visible ones in frames. Each map's 128x128 picture is uploaded
  once per change, and many changes in a frame (a wall of framed maps on
  Hypixel) go up in one batch. Test: `items/eternal_maps` (shots
  `held_ahead`, `held_down`, `one_handed`, `framed`).

- **Walls of item frames and display furniture** (`renderer/pipelines/item_entity/draw_memo.rs`, `item_entity.rs` `order_by_mesh`): each frame's and display's item model, tints and mesh, and each block display's model, are resolved once and kept until the packs or head skins change, instead of every frame. Cut-out item copies upload grouped by mesh, so a wall of frames is a few instanced draws instead of two per frame. In `perf/eternal_frames_paintings` (1,024 frames with maps and items, 34 paintings, 256 holograms, 256 displays): 72 to 80–90 fps, 1% lows 65 to 72–80; the GPU's entity pass went from 0.42 to 0.14 ms. Building the frames' draws still costs about 5 ms a frame there: the next thing to find.

- **Framed maps, faster** (`renderer/pipelines/map.rs`, `non_living.rs`, `renderer/mod.rs`): the 5 ms a frame that walls of item frames cost was framed-map quad building. Each map's framed quads (picture and on-frame decorations) are kept in map space and only moved under each frame's pose; the quad and vertex lists keep their capacity between frames. `perf/eternal_frames_paintings`: 77 to 186 fps, 1% lows 62 to 140. Pixels match.

- **Framed maps, 4 vertices a quad** (`renderer/pipelines/map.rs`): map quads are uploaded as 4 vertices and drawn through a repeating index pattern, one index buffer per frame in flight, instead of 6 vertices copied twice. `perf/eternal_frames_paintings` (65,792 map quads a frame) went from about 200–250 to 335–345 fps. A per-section timing of the heavy lobby found about 1.6 ms of CPU a frame spread over entity draw, nameplate text, entity collection and held items, none over 0.3 ms.

## Resource-pack item models

- **Resource-pack items**: an item model made of several generated models
  (Hypixel SkyBlock's drills are a head and a handle, each parented to
  `item/bow`) drew nothing; the parts' layers are now stacked into one flat
  item. Elements rotated with 1.21.11's `{"x", "y", "z"}` angles load.
  Test: `items/custom_item_models`, with the `eternal_custom_items` fixture
  pack.

- **Custom Item Textures** (CIT Resewn-style, our own code; `world/block/cit.rs`, hooks in `resources/resource.rs`, `world/block/{mod,model,render_assets}.rs`, `renderer/chunk/atlas.rs`, `entity_renderer.rs`, `net/connection.rs`, `app/core.rs`, the menu): OptiFine `optifine/cit` and `mcpatcher/cit` rules for items (`texture`, `model`, `texture.<layer>`), armor and elytra, matching `items`, `damage` (ranges, percent, `damageMask`), `stackSize`, `enchantmentIDs`/`Levels`, `nbt.display.Name`/`Lore` and other `nbt.*` against `custom_data` (also Hypixel's `ExtraAttributes` form), with `pattern:`/`ipattern:`/`regex:`/`iregex:`, `hand` and `weight`. A matching stack draws a generated item definition or equipment asset baked at reload, so tints and display transforms carry over. Not yet: `type=enchantment`, cube block items. Video Settings > Custom Item Textures (on). Test: `items/eternal_cit` (pack `eternal_cit`).

## Item models: composing large combinations on demand (2026-12-15)

A server pack (MineTanki on Minehut) defines each vehicle as a composite of
a body, a 66-way paint `select` and two 25-way `range_dispatch` parts:
~41,000 leaf combinations per item, 309 items. Every combination (up to
8192 per definition) used to bake as one whole mesh up front, about 3 s
and gigabytes per item; the user's client passed 10 GB joining. Now item
baking is split into `prepare_part` (each distinct part resolved and baked
once, shared across definitions) and `compose_item` (joining parts: quads,
tint offsets, the first part's display transforms, flat layers). A
definition whose composites multiply past `EAGER_COMBINATIONS` (64) and
past its own part count bakes only its default; another combination is
keyed `<definition>#c<leaf indices>` and composed from its parts the first
time a stack reaches it (`BlockRenderAssets::compose_lazy`), kept in
`item_composed`, and every item lookup falls back to it. Selects alone
(one part per case, e.g. a 600-case GUI picker) still bake up front.
Measured with the pack as a local fixture (`perf/eternal_heavy_item_pack`,
debug build): the pack loads in under 5 s and the client settles at
~1.64 GB (0.36 GB before the pack; its 16384x16384 item atlas is most of
the rest). The atlas takes the textures of every part of an on-demand definition
(`texture_names`), not only those its default combination uses; before,
a track or paint outside the default drew as the missing texture.

Atlas `paletted_permutations` sources (vanilla `PalettedPermutations`)
now feed the terrain and item atlas too (`renderer/chunk/paletted.rs`):
each listed texture recoloured per permutation, as sprite
`<texture>_<permutation>`, generated as an in-memory PNG beside the pack
textures unless a pack has that texture itself. Palettes resolve under
`textures/palettes/` as 26.x does (`minetanki:key`), else under
`textures/` as older packs wrote them (`minetanki:palettes/key`); the
text-object glyphs use the same lookup now. MineTanki's tank coats
(`garage/coat_solid`, `coat_light`) come from this.

Composed combinations are kept to the latest 256 (`COMPOSED_ITEMS_KEPT`);
one that dropped out composes again from its key, which lists the parts.
Their item meshes are capped the same way (`COMBINATION_MESHES_KEPT`):
past 256, the least recently drawn not looked up in the last two draws are
freed through the renderer's frames-in-flight `Retired` list. Before, a
garage turning a tank through new turret and hull angles kept every
combination for good, and memory crept up as long as one played.
`perf/eternal_item_combination_churn` (600 new combinations after 80
repeats, debug build): memory rises ~25 MB over the first ~250 and stays
flat after. `perf/eternal_memory_revisit` (seven round trips between two
far spots at render distance 12) holds between 450 and 500 MB with no trend.
