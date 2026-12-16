# Gameplay

What Eternal adds or fixes in how the game plays: zoom, movement, the camera
and hands, placing blocks, inventories, combat feedback and fishing. Code is
mostly in `eternal-game` (player, physics, interaction) and
`eternal-client-core` (`ui/`), with the per-frame phases in
`pomme-client/src/app/`.

## Zoom

Zoom is part of the game, after the Ok Zoomer mod's options, with the Zume
mod's defaults (since 2026-12-13, at the user's request). It was a built-in
plugin until 2026-12-15, when the user asked for it to be a native feature:
it now runs in the game itself and can't be turned off like a plugin.

- Hold **C** to zoom in 4x. The view eases out over 150 ms (3 ticks, a
  quartic ease-out), the cinematic camera smooths mouse look, and look
  slows with the zoom but never below 40% (Zume's `mouseSensitivityFloor`,
  on its curve: `floor + (1 - floor) * sqrt(fov multiplier)`). The
  crosshair and view bobbing stay as they are.
- While zoomed, scroll to zoom further or back (each step is 2^(1/2), about
  a Zume notch at 4x, up to 64x) and middle-click to return to 4x. Each
  zoom starts at 4x again.
- A `config/zoom.json` from before these defaults (no `defaults_version`)
  is replaced with them on load, changed by hand or not; changes made
  since are kept.
- Zoom, Zoom In, Zoom Out and Reset Zoom are in Key Binds under
  Zoom. The last three start unbound.
- **Zoom's settings** (Settings > Zoom, under Client) have Ok Zoomer's
  options: hold, toggle or persistent zoom; the zoom-in, zoom-out and scroll
  curves (instant, linear, smooth, sine, balanced, spring, ease out) and
  times; reduced sensitivity, its scale and its floor; the cinematic camera and its speed;
  hiding the crosshair, shrinking view bobbing, zooming the hands, a
  vignette overlay; and scrolling: on or off, middle-click reset, forgetting
  the zoom level, the default and maximum zoom and steps per doubling. Each
  change is saved to `config/zoom.json` and applies at once, even with the
  settings still open.

Its source is [`eternal-client-core/src/zoom.rs`](../../eternal-client-core/src/zoom.rs) (was `pomme-client/src/zoom.rs` before the crate split). The game
calls it each tick and frame, for the mouse wheel and a middle click, and for
its vignette over the HUD; its view changes combine with any plugins' before
they reach the camera.

## Movement

- **Always Sprint** (Settings > Controls) sprints whenever you move
  forward. **Auto Walk** is a key in Key Binds under "Eternal Client",
  unbound by default: it walks forward until you press it again, forward
  or back.

- **Inventory Movement**, after the InvMove mod (`app/input/inv_move.rs`;
  Settings > Controls, the last group): with the inventory, the creative
  inventory or any container open, forward, back, left, right, jump and
  sprint keep moving the player, and sneak too with **Sneak in
  Inventories** (off by default, so shift-clicks don't sneak). Mouse look
  stays off. A text field with focus (chat, signs, the anvil's name,
  creative and recipe book search), the pause menu, options, death and
  credits, and setting a key bind stop it, and keys a screen uses (hotbar
  digits, Q, F, E) never move. Keys held as a screen opens or closes carry
  over; toggled sprint and sneak keep the state they had when it opened.
  **Move on Hypixel** is off by default: on hypixel.net and its subdomains
  it works only when that is on, because anticheats commonly flag moving
  while clicking in an inventory. Test: `player/eternal_inv_move`.

- **Movement parity: lava, fluids, spectator, powder snow** (`physics/movement.rs`, `physics/movement/parity_tests.rs`, `physics/corrections.rs`, `net/environment_wire.rs` `gameplay_flag`, one-line hook in `app/core.rs`): matched to vanilla 26.4's bytecode. Lava travel (`travelInLava`), jumping in any fluid (`getFluidsToJumpIn`), per-fluid currents with `gameplay/fast_lava` scales, no fluid when a nearby column is unloaded, vanilla's minimum-push rule (also used by boats and items), Dolphin's Grace drag 0.96, the block speed factor after every move, `jumpOutOfFluid` only when jumping or swimming, spectator noclip, vy −0.1 over unloaded chunks, leather boots climbing powder snow, and stuck speed in cobweb, berry bushes and powder snow. The world border already collided. A new `position_corrections` counter and harness expect shows the server corrected nothing. Round 2: Levitation, Slow Falling's gravity cap (0.01 while falling) and fall-distance reset, lava halving fall distance, inside-block effects swept along each axis of every move (a fast cobweb crossing still slows), powder snow's 0.9-high shape while falling, and a passenger's `onGround=false`. Not yet: these effects while riding. Harness expects `position_mark`, `position_since_mark`, `position_min`/`position_max`. Tests: 14 tick-by-tick `parity_tests`, `player/eternal_fluid_parity` (vanilla server: lava, water, powder snow, a 40-block slow-fall drop, levitation, zero corrections).

## Camera, hands and placing

- **Third-person camera** (F5): it stops where vanilla's does, 8 rays from
  the eye against block shapes with no minimum distance, so backing into a
  wall no longer puts it inside the wall (`update_third_person_distance` in
  `renderer/mod.rs`). Glass, panes, bars and powder snow don't stop it, as
  in vanilla. Pulled in so close that it would sit inside your head, your
  model isn't drawn. In first person, the body's held items aren't drawn
  either; the hand draws them.

- **Placing a block dips the hand**: vanilla's `FirstPersonHandsAndItems`
  (`player/hand_height.rs`). A use that places a block (or any use in
  creative, and every item use) drops the held item and raises it again
  over three ticks, with the swing. A newly selected item now lowers the
  old one and raises itself, where Pomme swapped it on the spot. The tick
  runs in `app/core.rs`; the renderer draws the visible stacks lowered by
  `inverseArmHeight` (`held_item.rs`, `hand.rs`). Tests: `hand_height`
  unit tests, `player/place_block_swing` (shots `rest`, `swing`, `rising`,
  `settled`).

- **Placing swings for every block**: the client only knew an item placed
  a block when that block has a single state (stone, sand, planks), so
  logs, slabs, stairs, leaves, fences, doors, beds and the like placed
  (the server put them there) with no arm swing and no hand dip. Any item
  named as a block now swings and dips like vanilla's `BlockItem.useOn`,
  and one that would land inside you fails as vanilla's does
  (`HandItem::block_item`). The block still appears when the server says
  so; predicting each block's placed state is the TODO in
  `predict_place`. Test: `player/place_log_swing`.

- **Placement and use prediction** (`player/interaction/placement_state.rs`, one-line `// Eternal:` hooks in `player/interaction.rs`, `ultra_warm` set in `app/core.rs`, harness `expect block` `state = "k=v,..."`): the client predicts the state vanilla's `getStateForPlacement` picks for stairs (facing, half, corner shape), slabs (half, merging into a double), logs and pillars (axis), doors and beds (both halves, door hinge), fences and panes (connections), chests (single or double, partner flipped), signs (rotation or wall), buttons and levers (face), plus axe stripping, shovel paths, flint and steel and water/lava buckets (waterlogging; no water in ultra-warm dimensions). When unsure it predicts nothing and waits: walls, hanging signs, copper scraping and waxing, reshaping neighbours, doors near redstone. Tests: 14 unit tests, `blocks/eternal_place_prediction` (vanilla server, states checked with replies held and after, zero corrections).

- **Place sounds for every block, mining chips** (`player/place_watch.rs`, `particle.rs` `add_crack_effect`): placements the client can't predict (stairs, slabs, logs, doors, beds, signs, replaced grass or snow, items named apart from their block) play their place sound when the server's block update lands in the clicked or placed cell (or the other half), once, until 10 ticks after the ack; fluids and fire are skipped, and a predicted placement never doubles. Mining throws vanilla's hit particles each tick. Tests: `blocks/place_sounds`, `blocks/break_effects`.

## Inventory

- **Inventory extras** (`ui/item_extras.rs`): tooltips show durability left
  and food values without advanced tooltips; container screens get a
  search box that dims what doesn't match; middle-clicking a slot outside
  creative sorts its section, as the Client Sort mod does: one click at a
  time, each after a random wait between Controls' Sort Delay Min and Max
  (25 to 500 ms; 50 and 125 by default), stopping if the inventory changes
  under it or you click yourself;
  middle-clicking a hotbar slot locks it, so
  nothing moves, throws or drops it until it's unlocked. Test:
  `items/eternal_items`.

- **Client Sort, fewest clicks** (`ui/sort_plan.rs`, called from `item_extras.rs` `sort_clicks`): the sort plans the final layout first (same order as before), merges part stacks by pouring one picked-up stack over the others, then permutes with the cursor as the temporary: a cycle of k stacks costs k+1 clicks; stacks already in place are skipped, identical stacks are matched so the fewest move, and where vanilla would merge instead of swap the cycle is reordered (the shortest of 18 merge orderings that ends sorted). Same Sort Delay pacing, 40–65% fewer clicks: a messy chest 48 → 28, a full chest 114 → 42, a full player inventory 86 → 51; 400 random chests 13166 → 7062, all sorted; seven small cases match a brute-force minimum. Not done: re-planning after a server resync (the sort still stops when the inventory changes, you click or the screen closes). Tests: 11 `sort_plan` unit tests, `items/eternal_sort`, `items/eternal_items`.

- **Mouse Tweaks and More Mouse Tweaks** (`ui/mouse_tweaks.rs`; hooks in `ui/container.rs`, `app/phases/in_game.rs`, `ui/shift_sweep.rs`, `ui/item_extras.rs`, `app/input/controls.rs`, the Controls tab's "Mouse Tweaks" group): RMB drag with a carried stack puts one item into each slot entered (once per slot, including slots already holding it); LMB drag from a stack of the carried item picks up each matching stack that fits (a left press on anything else keeps vanilla's spread); Shift+LMB drag shift-clicks each slot (the existing sweep, now with an option); the wheel over a slot moves one item per notch between chest and inventory or main rows and hotbar (empty cursor; Normal, Inverted or Position-Aware direction; search order option). From More Mouse Tweaks, Alt+LMB drops a stack and an Alt drag drops each slot entered. Every gesture is ordinary vanilla clicks started by your own mouse, with no timers; locked hotbar slots are never touched. On Hypixel (whose forum reports bans for Mouse Tweaks) every tweak is off unless "Tweaks on Hypixel" is turned on. Not done: More Mouse Tweaks' Ctrl "all matching" variants (many clicks from one action), recipe-book scrolling and bulk craft or trade. Tests: 11 `mouse_tweaks` unit tests, `items/eternal_mouse_tweaks`, `items/eternal_items`, `items/eternal_sort`.

- **Shift-drag**: in any container screen, shift-click a slot and keep the
  button down: every other filled slot the cursor passes over is
  quick-moved too, once each (`ui/shift_sweep.rs`). Letting go of shift
  pauses it; letting go of the button ends it. Test:
  `player/shift_drag_inventory`.

## Combat and equipment

- **Combat feedback: hurt and death sounds, hit particles, freeze and spyglass overlays** (`app/combat_sounds.rs`, `app/combat_effects.rs`, `particle/combat.rs`, `ui/camera_overlays.rs`, small hooks in `net/entity_wire.rs`, `app/core.rs`, `ui/hud.rs`, `menu_overlay.rs` `CameraTexture`, `player/interaction.rs`): servers send `damage_event`, not a sound, so the client now plays vanilla's hurt sound itself: players by the synced damage type's `effects` (hurt, on fire, drown, freeze, berry bush), about 85 mob kinds from a table of 26.4 `SoundEvents` with vanilla volumes, pitch `(r − r) × 0.2 + 1` as `handleDamageEvent` does; death sounds the same way. Animate actions 1 and 2 give crit and enchanted-hit bursts, entity event 60 the death poof, event 17 a firework blast. The powder snow outline (ticks frozen / 140) and the spyglass scope with 0.1 FOV draw; using a spyglass now actually starts. Round 2: the `#minecraft:no_hurt_sound` damage types are skipped; the rocket's `fireworks` component colours the burst, fades to its fade colours and plays blast or large blast (near/far) and twinkle (star and creeper shapes draw as a ball, no trails); a nausea overlay (`nausea.png`, alpha with a green tint, not vanilla's additive blend or projection spin); an optional Low Health Warning edge vignette under Accessibility, off by default. Tests: `combat/hurt_sounds`, `combat/freeze_scope`, `combat/firework_burst`, `combat/crit_poof_lowhealth` (vanilla server; burst and poof screenshots checked, the low-health vignette not seen; particle scripts set `deterministic = false`).

- **Equipment breaking** (`app/equipment_break.rs`): broken tools and armour play their break sound and throw five item crumbs, for you, other players and mobs (entity events 47–52, 65 and 68), as vanilla's `breakItem` does. The sound is the stack's `break_sound` (default `entity.item.break`; shields and wolf armour have their own), in the entity's sound category, and a silent entity stays quiet. Test: `items/eternal_item_break`.

## Music

- **Situational music** (`eternal-audio` `tick_music`, the client's
  `situational_music`): vanilla `MusicManager.tick` over
  `Minecraft.getSituationalMusic`. The title screen plays `music.menu`; a
  world plays the `audio/background_music` attribute where the player
  stands (the biome's, else the dimension's: underwater, then creative,
  then the default), the End's dragon music while an End boss bar asks for
  it, and the credits on the win screen. A track whose `Music` may replace
  the current one stops a different track at once; otherwise the playing
  track finishes and the next waits between its minimum and maximum delay
  (the first 100 ticks after joining). Test: `world/situational_music`.
  Not yet: `audio/music_volume` (the pale garden's silence) and the Music
  Frequency option.

## Fishing

- **Fishing**: Pomme dropped fishing hooks. The hook is drawn now, facing
  the camera, with its line sagging to the rod in your hand (in first
  person, to the rod on screen), and the rod switches to its cast model
  (vanilla's `fishing_rod/cast`) in hand, on other players and in the
  hotbar while its hook is out (`app/phases/fishing_hook.rs`). Test:
  `items/fishing`.

- **Smooth fishing hook** (`entity/non_living.rs` `tick_fishing_hook`, `app/phases/fishing_hook.rs`): the bobber eases over 3 ticks to server moves, as vanilla does, and runs vanilla's client-side hook physics (flight, splash, bobbing, drag) between packets; bites and hooked entities stay with the server. The first-person line's rod end uses the FOV option (not the sprint-changed FOV) and the swing, as vanilla does. Test: `player/eternal_fishing_smooth`.
