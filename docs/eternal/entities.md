# Entities

Vanilla entity and block-entity models (`eternal-models`), poses as data
(`eternal-models/rigs/*.jpm`, run by `rig.rs`), resource packs' OptiFine
entity features (random and emissive textures, CEM models and animations,
as ETF and EMF read them), and the work that keeps crowds cheap. The entity
renderer is `eternal-render/src/renderer/pipelines/entity_renderer/`.

## Entity rigs as data (2026-12-16)

### Models read from the game's bytecode

`tools/model-gen/javap_model.py` runs a vanilla model's `createBodyLayer`
(or any `LayerDefinition` method) and an `AnimationDefinition` class's
static initializer straight from `javap -c` output, on a small symbolic
stack, and prints an `eternal-models` Rust function or keyframe JSON. The
breeze, camel, frog, ravager, vex and nautilus models
(`entity_model/newer_mobs.rs`) and their keyframes (`rigs/keyframes/`)
came from it on 2026-12-16; regenerate rather than edit them by hand. The
armadillo's hand-written keyframes match its output on all 49 channels.

- **`layer <Class> <method> [--deform g] [--rust name]`:** the layer, with a
  `CubeDeformation` argument of `g` where the method takes one.
- **`anims <Class>`:** every animation the class defines, as keyframe JSON.
  Prefix generic names (`idle`, `swimming`) with the mob's before adding
  the file to `KEYFRAME_FILES`, as the table is shared.

Vanilla mob poses are moving from Rust (`compute_*_anim` in
`eternal-models/src/entity_model*`) to data files in the same expression
language resource packs use for OptiFine CEM / Fresh Animations
(`.jpm`), run by the same engine (`optifine_entity::anim`):

- **Files:** `eternal-models/rigs/<name>.jpm`, embedded at build time
  (`rig::RIGS`). Repetitive ones are written by `tools/rig-gen/gen.py`;
  quadruped, chicken and spider are hand-written.
- **Engine:** `anim::compile_rig` compiles a rig against one model (lines for
  parts it lacks are skipped), and `Animations::apply_local` writes `rx/ry/rz`
  as the part's rotation and `tx/ty/tz` straight into its translation, the
  vanilla `PartAnim` convention, so nothing downstream changed. Compiled
  programs are cached per rig and model.
- **Inputs:** everything a pack can read, plus `rig_*` values only vanilla
  poses need (head pitch with overrides, flap, squish, tentacle angle,
  crouching, riding, aggression, raised arms, attack swing, bow, happy-ghast
  state). The renderer builds them once per entity per frame
  (`features::PoseInputs`) and shares them between the vanilla rig, worn
  armour layers and the pack's animations.
- **New functions:** `mth_sin`/`mth_cos`, Mojang's table sine, so data
  poses match vanilla bit for bit; `rem`, Java's truncating `%` (the
  language's `fmod` floors), for `Mth.triangleWave`.
- **Ported (all 43 setupAnim poses; the other 9 mobs are keyframe
  animations, below):** quadruped (pig, cow, sheep...), chicken, spider,
  silverfish, endermite, blaze, tadpole, squid, magma cube, ghast (and happy
  ghast), phantom, humanoid (players), zombie, skeleton, villager, enderman,
  iron golem, snow golem, dolphin, fish (cod, salmon, tropical, puffer),
  hoglin/zoglin, wither, goat, polar bear, witch, arrow, allay, boat,
  parrot, bee, turtle, armor stand (and its armour), wolf, cat/ocelot,
  strider, end crystal (its tilted spins as matrix entries turned back into
  angles), guardian (eye aim computed in `rig_inputs`), illagers, piglins
  (brute, zombified), panda, horses (donkey, mule, babies), elytra, and the
  ender dragon (2026-12-16; `tools/rig-gen/dragon.py` writes it: the neck
  and tail chains place each bone off the last, reading the flight history
  as `rig_hist_yrot_N` and `rig_hist_y_N` inputs, heights relative to the
  newest sample; checked over 300 flights to 1e-3, as errors add up along
  a 12-bone chain).
- **Checks:** each port has a parity test (`rig::tests`) comparing the full
  part transforms of the rig and the old Rust pose over 200 random inputs
  (1e-4), and `every_rig_line_compiles` fails if any line doesn't compile
  (a typo would otherwise show only as a part that stopped moving). The Rust
  poses stay, `#[cfg(test)]`, as those tests' references.
- **To port another:** write the rig (or add it to `gen.py`), add it to
  `RIGS`, add a parity test, switch its `AnimationType` arm in
  `compute_base_anim` to `rig("name")`, and mark the Rust function
  `#[cfg(test)]`. Add a `rig_*` input in `anim.rs` (`Param` and `PARAMS`) and
  `features::rig_inputs` when the pose reads something new.
- **Keyframe mobs (bat, rabbit, armadillo, sniffer, creaking, copper golem,
  warden, fox, axolotl):** their 44 animations are data too, in
  `eternal-models/rigs/keyframes/<mob>.json` (Mojang's `AnimationDefinition`
  shape: length, looping, channels of part/target/keyframes with `linear` or
  `catmullrom`), parsed once on first use (`kf_table`). They run on the
  generic keyframe interpreter (`KfAnim`); a pack or a new mob only needs a
  new file entry. `keyframe_json_matches_the_rust_tables` checks every value
  bit for bit against the old Rust tables (kept `#[cfg(test)]`); the
  generator is `~/.cache/eternal-dev/helpers/kf_to_json.py`. Which animation
  plays when (rolling up, digging, sniffing) is still each mob's Rust state
  logic.
- **Not done:** GPU skinning. Entities are already instanced per model;
  part matrices are still built on the CPU.

## OptiFine entity features (ETF, EMF, CEM)

- **Entity Texture and Model Features** (`renderer/optifine_entity/`, `renderer/pipelines/entity_renderer/features.rs`): resource packs' OptiFine-format entity features, as the ETF and EMF mods read them, in our own code. Random textures (`optifine/random/entity/**`, `optifine/mob/**`): numbered alternatives and `.properties` rules on name, biome, height, profession, colour, baby, health, moon phase, day time, weather, size and block; each mob's pick is seeded by its UUID and made when it spawns or changes, never per frame. Emissive `<texture>_e.png` layers drawn full-bright (suffix from `optifine/emissive.properties`). Custom models (`optifine/cem/<entity>.jem`, `.jpm` part files) replace or attach to vanilla parts by name, with their own texture. A direct submodel's inverted `translate` is measured from the feet and a deeper one's from its parent's pivot (boxes sit on the part's own pivot); a part keeps its place when its parent moves, `headwear` splits the hat off humanoid heads, vanilla poses apply as the change from vanilla rest, and layers such as sheep wool keep vanilla transforms. Animations in `.jpm` part files run before the model file's own; animation `tx ty tz` follow Fresh Animations' frame per depth; alias names cover the horse (`neck`, `mouth`, legs, chest) and cat tail; `emf/cem` is read too; variables `pos_*`, `rot_*`, `frame_time`, `frame_counter`, `rule_index`, `wraprad`/`wrapdeg` (and `is_in_lava`, `is_on_shoulder`, `is_tamed`, `player_pos_*` read as 0). Checked against Fresh Animations (cow, pig, sheep, chicken, zombie, skeleton, creeper, villager, wolf, cat, horse) with animations running; FA+Player: player expressions get `is_jumping`, `move_forward`/`move_strafing`, `is_swinging_*_arm`, `is_using_item`, `is_blocking`, `is_holding_item_*`, `is_right_handed`, `is_crawling`, `is_gliding`, `is_swimming`, `fluid_depth_up`, `is_in_gui`, `is_first_person_hand` and `nbt()` (held item, flying, sleeping), filled for the local and remote players by a hook in `in_game.rs`; before, every line using one was dropped, so only idle played. `is_climbing` reads false and remote players' movement is approximated. A model with no geometry no longer crashes the client (`rhi/vulkan` buffers are at least 4 bytes). `.jem` `animations` (OptiFine's expression language: entity variables, `var.*`/`varb.*` per entity, `rx`..`sz`/`visible`, functions and boolean operators) are compiled once at load and run after vanilla's pose, only for models that have them (`optifine_entity/anim.rs`). Settings > Quality: "Custom Entity Models" and "Random/Emissive Entity Textures", both on; without such a pack nothing extra runs. Not covered yet: `visible_boxes`, animations in `.jpm` files, `day_time`/`pos_*` and similar variables, `sprites`/`baseId`, random models, emissive overlay layers, block entities and players. Tests: `entities/etf_random_textures`, `entities/etf_emissive`, `entities/cem_model` (fixture pack `eternal_entity_features`), `perf/entity_features_mobs`.

- **Fresh Animations + FA+Player fixes** (`renderer/optifine_entity/rot.rs`, `root.rs`, hooks in `features.rs`, `cem.rs`, a forward-parent guard in `entity_model.rs` `compute_part_transforms_into`, `anim.rs`): `rot_x`/`rot_y` were passed in degrees and wrapped at ±180, so FA's `yaw_speed`/`pitch_speed` clamps saturated and a turn across the wrap was a full revolution in one frame (the "seizure" when turning); they're radians now and `rot_y` is continuous across the wrap. FA+Player's `root` part (tilt and lift of the whole player while walking and sprinting) was an orphan, so none of it applied; parentless parts now hang from `root` when a model has one, and top-level translations keep the model origin. Not reproduced: the floating hat layer (the harness skin has no hat) and "two cubes in the chest". Tests: `optifine_entity` unit tests (35), `entities/cem_model`, `entities/etf_emissive`.
- **Armour on pack-animated mobs** (`entity_model` `follow_transforms_into`, `WornPoses::pose`): armour and other worn pieces on a mob drawn with a resource pack's model take its animated parts' transforms by name, as vanilla's `HumanoidModel.copyPropertiesTo` copies the head's, body's, arms' and legs' poses onto armour (and as EMF shows it). Before, armour was posed by the vanilla rig alone and stayed in vanilla's pose while the pack's mob moved. Parts the pack's model lacks (the helmet's hat layer) hang from their parent as usual. Tests: `follow_tests` in `humanoid_models.rs`, `entities/fresh_animations_armor` (needs the Fresh Animations fixture).

- **Custom-model variables settle on first sight** (`renderer/optifine_entity/settle.rs`, a hook in `anim.rs` `apply`): Fresh Animations snaps its smoothed `var.*` copies of height, speed and turn to the entity only while `age < 9`; ours started at 0, so a model first drawn later (the local player on the first F5, a mob back in view after 2 s or more) played a landing squash and wrong jump amplitude for about a second. Before such a model's first frame its steps run 12 quiet frames of 0.1 s with the same inputs (few and long, since a crowd coming into view settles at once). FA+Player's other inputs were logged per frame for sprint, jump, sprint-jump and a fall, and match OptiFine's units and signs; the user's running and jumping report is not yet reproduced beyond this. Tests: 2 unit tests, `entities/cem_model`, `entities/etf_emissive`, `blocks/eternal_custom_anim`.

- **CEM part files keep their order** (`renderer/optifine_entity/cem.rs`): a `.jpm` part file's animations were re-read through `serde_json::Value`, which sorts keys, so their steps ran alphabetically. Fresh Animations' villager (`villager.jem` → `root` → `villager_animations.jpm`) sets `body.ty = head.ty + …` after writing `head.ty`; sorted, the body read head's rest value and sat 24 px off. The torso vanished, the crossed arms sat back, and the clothing layers, drawn on the same posed mesh, went with it. Part files now keep file order. Test: `part_file_animations_keep_file_order`; `entities/cem_model`, `entities/etf_emissive`, `blocks/eternal_custom_anim`.

- **Saddles and body armour** (`entity_renderer/equipment.rs`
  `saddle_for`, `body_armor_for`): vanilla's `SimpleEquipmentLayer`s draw
  the saddle slot's item on striders, pigs (`PIG_SADDLE`, the pig mesh at
  0.5), horses, donkeys, mules and the undead horses
  (`EquineSaddleModel`: saddle, bit, and the reins only while ridden, each
  at its equine's size), and the body slot's horse armour (`HORSE_ARMOR`,
  `createBodyMesh(0.1)`) and wolf armour (`WOLF_ARMOR`, 0.2), adults only.
  Not yet: camel and nautilus saddles, wolf armour cracks, baby armour.
  Test: `entities/saddles_and_body_armor`.
- **Blocks on mobs** (`entity_renderer/poses.rs` `block_layer_poses`, the
  client's `mob_anims.rs` `layer_block`): an enderman's carried block, a
  mooshroom's three mushrooms (`MushroomCowMushroomLayer`), a snow golem's
  carved pumpkin (`SnowGolemHeadLayer`) and an iron golem's offered poppy
  along its right arm while `offerFlowerTick` runs (`IronGolemFlowerLayer`)
  draw as block models in the mob's pose. Tests: `entities/iron_golem_poppy`
  (with the harness's `golem_flower` step).

## Fresh Animations: villager outfits, hats, witch hat, golem legs

- Layers vanilla draws on the body's own mesh (villager biome outfit,
  profession, level badge; `VillagerProfessionLayer` uses the parent
  model) get the custom model too and share its pose
  (`body_mesh_layer` in `entity_renderer/features.rs`); the no-hat outfit
  hides its hat parts.
- A jem entry no animation moves, under one the animation lifts from where
  the jem put it, rides on that parent (`keep_place` in
  `optifine_entity/anim.rs`): FA's villager hat under the `head` that sits
  at the feet until its animation lifts it to the neck.
- A direct submodel's `ty` is read from its parent at rest and the
  submodel moves with the parent: FA's iron golem lifts `right_leg` by 24
  and sets its legs back with `right_leg2.ty = 24`.
- An empty jem entry hides the vanilla parts under it (FA's witch hides
  vanilla's hat tiers by emptying `headwear`).

Tests: `entities/villager_fresh_animations`,
`entities/fresh_animations_gallery`, `player/fresh_animations_player`; they
need the user's packs unzipped as the git-ignored fixtures
`FreshAnimations_test` and `FAPlayer_test`.

## Mobs and players

- **Mannequins** (`entity/mannequin.rs`): 26.x mannequins were not drawn at all. They now draw as players, with their profile's skin (textures, id or name) or the nil profile's default skin, their shown model parts, and their description ("NPC") under their custom name within 10 blocks. Test: `entities/eternal_mannequins` (its setup step still needs a fix).

- **26.4 zombie data indices** (`net/entity_data.rs`, `entity/mod.rs` `apply_entity_data`): 26.4 zombies sync a freezing conversion flag at 19 (`DATA_FROSTBITE_CONVERSION_ID`), which pushes the zombie villager's cure flag to 20 and its villager data to 21. The client read the type and profession only up to 20, so zombie villagers drew as plains/none, and it read the cure at 19. Both now follow 26.4, and either conversion (drowning or freezing) shakes a zombie, as vanilla's `isShaking` does. Tests: `zombie_conversions_follow_the_26_4_indices`, `entities/villagers`.

## Crowds, holograms and name tags

- **Faster crowds, holograms and name tags.** These cut the CPU time of
  server lobbies, with their many NPCs and floating text; none of them
  changes a pixel. In a test lobby (128 armored NPCs, 128 holograms,
  64 items), frame time fell by a third: 809 to 1,171 fps, and 1% lows
  310 to 586 fps.
  - Armor (`entity_renderer.rs` `WornPoses`): each worn piece used to
    pose its wearer's skeleton again, with fresh allocations. Now a piece
    on the wearer's own skeleton takes the wearer's pose, and pieces
    sharing another skeleton share one pose.
    Since 2026-12-16 armour on a player-model skeleton (players,
    mannequins, NPCs) takes its wearer's transforms too: its parts are a
    same-named subset of the wearer's, posed alike (`part_map_onto`),
    where the player's outer-layer parts made every piece pose afresh.
    Debug builds compare each such piece against a fresh pose.
  - One animation per mob per frame (2026-12-16, `anim_memo`): a held
    item or worn head runs the mob's animation first, and the body's draw
    takes it instead of running the rig again.
  - The frame's entity list is sized once (`in_game.rs`), not grown by
    doubling through copies of every large entry.
  - Together, the busy-hub scene (`perf/eternal_lobby_heavy`) went 723 to
    860 fps and its 1% low 422 to 465 fps.
  - Holograms (`draws_nothing`): an invisible, unglowing entity with no
    layers and nothing worn is no longer animated and posed only to draw
    nothing. Servers' hologram armor stands are such entities.
  - Held items (`BakedEntityModel::compute_part_transform`): a mob's
    hand is posed alone, through its parents, not by posing the whole
    model.
  - Name tags (`nameplate.rs`): each glyph is looked up and placed once,
    then written for both of the tag's passes. Before, every glyph was
    looked up three times and placed twice. Both passes' vertices now go
    straight into the GPU buffer instead of being copied into one list
    first.
  - World text (`world_text.rs`): each letter is one 64-byte quad instance
    (a corner, its two edges, the UV rectangle, colour and flags) that the
    vertex shader, and a shader pack's text prelude, expands to its four
    corners with the same float additions the CPU made; it was four 32-byte
    vertices. The three lists (see-through, shared, depth-tested) are
    written straight into the frame's mapped buffer, each in its own region,
    where they were built in `Vec`s and copied in; each pass draws its two
    lists with a draw each. Backdrops carry their four corners as given.
  - Signs (`sign_text.rs` `SignLayouts`): each sign face's lines are wrapped
    and measured once and kept, and laid out again only when its text or
    block changes, where every line of every sign was each frame.
  In a heavier test hub (`perf/eternal_lobby_heavy`: 128 holograms, 128
  armored player-model NPCs, 64 minion stands with heads, 64 items, 50 item
  frames, 25 signs and 25 banners), these last three took it from 693 to
  1,053 fps (1% lows 435 to 556).

- **Held items and world text** (`renderer/held_memo.rs`, `renderer/pipelines/world_text.rs`): mob held and worn items are resolved once per stack and context (capped at 2048, cleared on resource reload) instead of by string every frame; a player head still looks up its skin each frame. World-text vertices are 32 bytes instead of 48 (colour as 16-bit unorm, layer, texture select and light packed in one `u32`). In `perf/eternal_lobby_heavy` the text upload went from 0.20 to 0.13 ms and held-item layers from 0.16 to 0.10 ms of CPU a frame.
