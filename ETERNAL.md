# Eternal Client

Eternal Client is a personal fork of [Pomme](https://github.com/PommeMC/Client)
(GPL-3.0-or-later). It adds joining Minecraft 26.4 servers and has its own
launcher. Pomme's own README describes the client underneath.

It targets Linux and Windows alike. Platform-specific work (thread priority,
timers, file I/O) comes with the other platform's equivalent or a `cfg`
fallback, and performance work should help both.

Performance ideas that were measured and not kept (and why, with the
numbers and the code of each attempt) are in
[docs/eternal/PERF_DECISIONS.md](docs/eternal/PERF_DECISIONS.md).

## Install (Linux)

You need the build dependencies in [BUILDING.md](./BUILDING.md). Then run:

```bash
scripts/install.sh
```

The script does three things:

- builds the game and the launcher in release mode
- installs the launcher as `~/.local/bin/eternal-client`, with an **Eternal
  Client** entry in your app menu
- stages the game build for the launcher in
  `~/.local/share/eternal-client/launcher/dist`

Open Eternal Client from the menu. Its one button changes with what the game
needs:

- **Install** copies the game in and downloads the Minecraft assets it draws
  with.
- **Update** appears after a later `scripts/install.sh` has staged a newer
  build.
- **Play** starts the game.

From the launcher you can:

- sign in with a Microsoft account (top right)
- choose where Play goes: the title screen, one of your servers or one of your
  worlds
- use the gear menu to repair the game files, open the game folder, plugins
  folder or log file, or change what happens when the game starts (below)
- watch the game's log as it runs, with "Show the game log while playing" in
  the gear menu

When the game starts, the launcher gets out of the way: its window goes
away and comes back when the game exits, the way Prism Launcher's does. If
the game crashed, the launcher comes back showing its log. Two settings in
the gear menu change this (turning one on turns the other off):

- **Show the game log while playing** keeps the window open on the game's
  log instead. Lines stream in as the game writes them, coloured by level
  (errors red, warnings amber, debug and trace dim), in JetBrains Mono. The
  view follows the end while you're at the bottom; scroll up and it stays
  put, and **Jump to end** follows again. You can filter the lines by text
  and by level, turn line wrapping off (then it scrolls sideways), copy the
  lines shown, clear the view, and open the log file or its folder. When
  the game exits the view says how (in red if it crashed) and stays until
  you close it or play again. It keeps the newest 50,000 lines; the file
  keeps them all.
- **Close the launcher when the game starts** quits the launcher outright.

The launcher reads the game's output through pipes and writes it to
`~/.local/share/eternal-client/launcher/latest.log`, colour codes stripped,
whether the log view is open or not. The game prints info and above there
unless `RUST_LOG` asks for more; its own log in `profiles/default/logs` has
debug lines too. Closing the launcher's window while the
game runs keeps the launcher going, out of sight, until the game exits, so
the game's output always has somewhere to go.

To remove the launcher and the installed game, run:

```bash
scripts/uninstall.sh
```

Your worlds, settings, accounts and assets stay in
`~/.local/share/eternal-client`.

## Plugins

Plugins are client mods written in Rust. Each one is a shared library
(`.so` on Linux) that the game loads at start from the `plugins` folder in
the game folder: `~/.local/share/eternal-client/profiles/default/plugins`.
The launcher's gear menu opens it.

They run as native code. Each call goes straight through a function pointer,
with nothing serialized or interpreted, so a plugin runs as fast as the
game's own code. With no plugins installed the hooks cost nothing. A plugin
gets these events:

| Event | When | Can cancel |
| --- | --- | --- |
| `load` | the game starts | |
| `join`, `leave` | entering or leaving a world or server | |
| `tick` | 20 times a second in a world | |
| `hud` | each frame with the HUD shown; draw rectangles and text here | |
| `chat_received` | a chat or system message arrives | yes: hides it |
| `chat_send` | the player sends a line or `/command` | yes: makes client commands |
| `key_pressed` | a key or mouse button goes down in a world with no screen open | yes: the game ignores it |
| `frame` | each frame in a world, before the camera is placed, with the partial tick | |
| `scroll` | the mouse wheel turns in a world with no screen open | yes: the hotbar stays put |

During an event a plugin can read the player (position, facing, health,
food, level, game mode), the screen size and FPS, which keys are held, and
whether a key bind is held by its id (`key.eternal.zoom`), so it follows the
player's Key Binds. It can show or send chat, write to the game log, and get
a `config` folder for its settings. It can also change the view: field of
view, the held items' field of view, mouse look speed, the smooth camera,
view bobbing and the crosshair.

**Settings > Plugins** (Options > Settings..., the Plugins tab) lists every plugin with an ON/OFF switch. A switch
takes effect at once and is remembered in `config/plugins.json`; a library
plugin that is off isn't even opened at the next start. **Open Plugins
Folder** opens the folder. Type `.plugins` in chat for the same list. Start
the game with `--no-plugins` to skip them all.

### WebAssembly plugins and UI edits (2026-12-16)

A `.wasm` file in the same `plugins` folder is a **WebAssembly plugin**: it
runs in an interpreter (`eternal-wasm`, on wasmi) with no access to files,
the network or the machine, and each call into it has an instruction budget
(a plugin stuck in a loop is stopped, like a native one that panics). It
gets the same events as a native plugin (tick, chat received and sent, keys,
join, leave, frame, scroll), can cancel the same ones, and can show and send
chat lines. Write one in Rust with `eternal-wasm-sdk`; the example is
`plugins/example-wasm-ui` (build it with `cargo build -p example-wasm-ui
--release --target wasm32-unknown-unknown`). It lists in Settings > Plugins
with the others.

**Every part of the interface can be edited**, by WebAssembly plugins
through `ui::edit` (the `eternal-gui` crate does the work):

- Each part of the frame is a **surface**: `hud`, `chat`, `tab_list`,
  `subtitles`, `toasts`, `voice`, `debug` (F3's columns), `debug.eternal`,
  `hud.autosave`, `benchmark`, and every screen as `screen.<name>`
  (`screen.pause`, `screen.inventory`, `screen.container`,
  `screen.creative`, `screen.death`, `screen.sign`, `screen.book`, and
  each menu, as `screen.title` or `screen.options_video`). Elements drawn
  before the first surface (name tags and other world overlays) are
  `world`.
- An edit names surfaces (`*` matches anything), a **target** (node ids
  such as `debug/columns/left/fps`, elements as `hud/#12`, text the target
  contains, or a kind: `text`, `rect`, `image`, `item`, `tooltip`) and an
  **action**: hide, move, scale, recolour, retext, or insert a node of the
  plugin's own (laid out with anchors, padding and rows/columns).
- **F3 is a node tree**: each line is `debug/columns/left/<label>` or
  `.../right/<label>` (the text before its colon), so a plugin can hide or
  move single lines and the rest of the column closes up. Its layout is kept
  and reused while its text doesn't change.
- **Named groups on the other surfaces** (`eternal_gui::group`): the HUD's
  pieces are `hud/crosshair`, `hud/hotbar`, `hud/attack_indicator`,
  `hud/item_name`, `hud/action_bar`, `hud/effects`, `hud/boss_bars`,
  `hud/scoreboard`, `hud/hearts`, `hud/food`, `hud/armor`,
  `hud/mount_hearts`, `hud/bar` (XP, jump or locator bar), `hud/level`,
  `hud/locator`, `hud/air`; chat's are `chat/history`, `chat/restricted`,
  `chat/queue`, `chat/scrollbar`, `chat/input`, `chat/suggestions`,
  `chat/tooltip`; every menu button is `<screen>/button/<label>` and slider
  `<screen>/slider/<label>` (the label before any `:`, as
  `screen.options_video/slider/render_distance`); Settings rows are
  `row/<label>`, headings `header/<label>` and sidebar tabs `tab/<name>`.
  An edit by a group's id acts on it as one piece (a scale about its own
  corner). `ui::surfaces()` lists the groups with their boxes, then the
  single elements (`hud/#12`) as before. The example plugin lifts
  `hud/hotbar` and hides `hud/food` (`ui/wasm_plugin` test).
- Edits are applied by the game each frame; nothing runs in the plugin per
  frame unless it asks for the frame event. A plugin's edits go when it
  stops. `ui::surfaces()` lists what the last frame drew, with ids, texts
  and places.

### Entity rigs as data (2026-12-16)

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

### Discord Rich Presence (2026-12-16)

`eternal-client-core/src/discord.rs`. A worker thread connects to Discord
and sends updates, so a slow Discord never stalls the game; with Discord
closed it retries every 20 s. Discord shows the application's name and
logo as the title, then "Playing Minecraft <version>" and "In the menus" /
"Singleplayer: <world>" / "Multiplayer: <server>" (a bare IP never shows),
with the time in it. Settings > Discord turns it off or hides each piece,
at once (`DiscordOptions`, saved as `discord` in options.json).
`AppCore::tick_discord` syncs options and state each frame and starts the
worker the first time it's enabled. It needs the "Eternal Client" Discord
application's id in `APP_ID` (or `ETERNAL_DISCORD_APP_ID`) and an art
asset named `logo` (`tools/windows/eternal-icon.png`); until then it stays
off and Discord's own game detection shows the process name.

### Windows installer (2026-12-16)

`tools/windows/build-launcher.sh <version>` builds `EternalClient-Setup.msi`:
the launcher cross-built for Windows, installed to Program Files with Start
Menu and Desktop shortcuts. The launcher, when nothing is staged locally,
installs and updates the game from the newest release on the server
(`eternal-launcher/src/game.rs`). `tools/eternal-release.sh` publishes the
MSI with each release. Untested on real Windows so far.

### Zoom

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

Its source is [`pomme-client/src/zoom.rs`](pomme-client/src/zoom.rs). The game
calls it each tick and frame, for the mouse wheel and a middle click, and for
its vignette over the HUD; its view changes combine with any plugins' before
they reach the camera.

### Writing one

Make a library crate that depends on `eternal-plugin-api` and builds as a
`cdylib`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
eternal-plugin-api = { path = "../eternal-plugin-api" }
```

Implement `Plugin` and export it:

```rust
use eternal_plugin_api::{Ctx, Flow, Plugin, export_plugin};

struct Hello;

impl Plugin for Hello {
    const NAME: &'static str = "Hello";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn load(_ctx: &mut Ctx) -> Self {
        Hello
    }

    fn chat_send(&mut self, ctx: &mut Ctx, message: &str) -> Flow {
        if message == ".hello" {
            ctx.show_chat("Hello from a plugin!");
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

export_plugin!(Hello);
```

[`plugins/example-hud`](plugins/example-hud/src/lib.rs) is a complete
example. It draws a panel with your coordinates, facing, FPS and time in the
world. H or `.hud` toggles it. To build and install it:

```bash
cargo build --release -p example-hud
```

```bash
mkdir -p ~/.local/share/eternal-client/profiles/default/plugins && cp target/release/libexample_hud.so ~/.local/share/eternal-client/profiles/default/plugins/
```

Things to know:

- The boundary between game and plugin is a versioned C ABI, not Rust's
  unstable one. A plugin built with any Rust version works with any game
  build that has the same `ABI_VERSION`. The game refuses plugins built for
  another version.
- A panic inside a plugin is caught at the boundary. The game logs it, stops
  calling that plugin and carries on. Don't build plugins with
  `panic = "abort"`, or a panic closes the game.
- Plugins are code running with your permissions, like Fabric mods. Install
  only ones you trust.

## Multiplayer search and pinned servers

- A search box under the title of Play Multiplayer (same look and size as Select World's)
  filters the list live by name or address, any case. Rows map back to the real list, so
  Join, Edit, Delete, Pin and the move arrows act on the server you see. A selection the
  filter hides is dropped. Each visit from the title or main menu starts with an empty
  search; Add, Edit, Delete and Direct Connection keep it.
- Pin / Unpin sits in the second button row (five buttons now, spanning the width of the
  row above). Pinned servers sit at the top in pin order (a pin goes to the end of the
  pinned group) and show a small gold tack after the name. The hover move-up/down arrows
  work inside a group: pinned servers reorder their pins, the others swap in the list, so
  pinned stay on top.
- Pins are stored in `eternal_server_pins.json` in the game dir (`[{name, address}]`),
  never in the server list file, so vanilla and other launchers read that file unchanged.
  Editing a server keeps its pin; deleting it drops the pin.
- Code: `ui/server_pins.rs` (pins, filter and ordering, unit tests); hooks in
  `ui/menu/servers.rs` and `ui/menu/mod.rs` marked `// Eternal:`. In-game test:
  `ui/server_list_search`.

## Settings search (Options)

- A search box at the top of Options (left of the title) filters every option of every
  settings screen: Video Settings (General, Quality, Performance, Shaders, Updates, Profiles),
  Controls, Chat, Accessibility, Plugins and Voice Chat (the Settings tabs), plus Options'
  own FOV, Music & Sounds, Skin Customization, Online, Mouse and Font Settings. Language and
  Resource Packs are lists, not options, so they show as buttons that open those screens.
- Matches are the real, working controls in one scrollable list, each under a small grey line
  naming its screen ("Video > Performance"). A word matches the option's name, its screen or
  its description, any case; several words all have to match. A click flips or cycles the
  option, a drag on a slider's track moves it, and the hover tooltip carries the description,
  all through the handlers the option's own screen uses (`apply_option_click`,
  `apply_slider`, and the Plugins/Voice handlers), so nothing is per-option. Options inert in
  this client (disabled on their own screen) are left out of the grid screens' results.
- Clearing the box (its cross, or Esc) brings the normal Options screen back. Leaving Options
  empties the search.
- How: Video Settings' tabs already build their options as rows (`video_groups`); the
  vanilla-style grid screens are read by a capture hook in `build_options_grid` (the
  screen's builder hands over its rows instead of drawing). This is the real-controls
  version, not the navigate-and-highlight fallback.
- Code: `ui/menu/options/video_settings/settings_search.rs` (collection, filter, results
  screen, unit tests); hooks marked `// Eternal:` in `ui/menu/options.rs`, `mod.rs`,
  `servers.rs` (the text field target) and `video_settings.rs`. In-game test:
  `ui/settings_search`.

## Tooltips: scrolling and shulker box contents

- A tooltip taller than the screen (a book, a heavily enchanted or modded item, long
  lore) scrolls with the mouse wheel while you hover it, two lines a notch. Shift + wheel
  scrolls one wider than the screen sideways. The wheel is only taken while the tooltip
  on screen actually overflows, so every other tooltip, the container and the hotbar
  behave as before. Hovering another item starts at the top again. The scroll is clamped
  to the tooltip's ends, so it can't leave the screen, and a tooltip that fits is laid
  out exactly as vanilla does.
- Hovering a shulker box (any colour) that carries the `container` component draws its
  contents above its name's remaining lines as a 9x3 grid of item icons with counts, in
  the vanilla tooltip frame. The grid sits on a faint panel in the box's colour. An empty
  box, or one whose `tooltip_display` hides `container`, shows the plain tooltip. The
  grid replaces vanilla's list of the first few item names ("... and N more"), which it
  makes redundant; any other lines (lore, durability) stay below it. Display only: the
  server's own component data is shown as sent, so it works on Hypixel and other servers.
- Code: `ui/tooltip_scroll.rs` (scroll state, wheel hook and tests), `ui/shulker.rs`
  (tint table, slot padding, element), `pomme-item` `ContainerContents` component;
  `scrolled_tooltip_box` and `push_shulker_tooltip` in `menu_overlay.rs`. Hooks marked
  `// Eternal:` in `app/input/mod.rs` (wheel), `ui/common.rs`, `ui/creative_inventory.rs`
  and `renderer/mod.rs`. In-game tests: `items/shulker_preview`, `items/tooltip_scroll`.

## Server plugins (per-world, singleplayer only)

A server plugin is a native library (`.so` / `.dll`) that reshapes ONE singleplayer world,
built against `eternal-server-plugin-api` (separate from the client's `eternal-plugin-api`).
Install: `<game dir>/server_plugins/<id>/plugin.json` + the library
(`lib<id>.so`, `<id>.dll`; dashes in the id become underscores; `"library"` overrides).
`plugin.json`: `{ "id", "name", "version", "description" }`.

- Choose them in Create World > More > Plugins (ON/OFF per plugin). The world sidecar stores
  `server_plugins: [{id, version}]`. Edit World lists them read-only (changing worldgen plugins
  on an existing world would reshape new chunks against old ones).
- Only the integrated server of a world that lists them loads them (`PluginSession` in
  `pomme-singleplayer/src/server_plugins.rs`, dropped after the server stops: hooks cleared, instances
  destroyed, library unloaded). Multiplayer never loads one; a vanilla server join afterwards is untouched.
- Opening a world whose plugin is missing is refused with a message (terrain would differ). A different
  installed version only logs a warning.
- ABI: `SERVER_ABI_VERSION = 1`, entry `eternal_server_plugin_entry(abi) -> *const ServerPluginVTable`,
  append-only tables with `size`. A panic is caught; the plugin is turned off for the session.
- Hooks (SteelMC `steel-worldgen/src/eternal_hooks.rs`, `// Eternal:` call sites in `noise/noise_chunk.rs`,
  `utils.rs`, `biomes/climate_sampler.rs`, `steel-core` `server/run_loop.rs` + `server/mod.rs`):
  Steel's density functions are transpiled at build time, so hooks are post-filters on router values.
  - `FinalDensity` (terrain): per block after interpolation + beardifier, and in the surface-height scans.
    The air-skip shortcut and the `preliminary_surface + 16` height cap are off while it is hooked.
    The hook can read vanilla Depth/Continentalness/Erosion/Ridges/Temperature/Vegetation via `Sampler`.
  - Climate entries (Temperature, Vegetation, Continentalness, Erosion, Depth, Ridges): the overworld biome
    source only (biomes, not terrain shape).
  - `world_loaded(dimension, seed)` and `tick(n)`.
  - Read-only host values: min_y, height, sea_level (compiled constants, not changeable).
  - Overworld only. Not hookable: the internal spline/offset/factor/jaggedness (baked into the compiled
    final density), the preliminary surface level, aquifer noise, noise settings.
- Write one: `[lib] crate-type = ["cdylib"]`, depend on `eternal-server-plugin-api`, implement `ServerPlugin`
  (`create`, `hooked_entries`, `router`, `world_loaded`, `tick`), `export_server_plugin!(Type)`.
  Complete example: `plugins/example-terrain` (raises inland land via FinalDensity, reads Erosion and
  Continentalness). Hooks run on many threads at once: keep state behind locks, keep `router` cheap
  (it is called per block of new terrain).
- Tests: `cargo test -p eternal-server-plugin-api --features host`, `cargo test -p pomme-singleplayer server_plugins`,
  Steel `cargo test -p steel-worldgen eternal_hooks`, client `server_plugins`/`world_list`;
  in-game `world/server_plugin_terrain`, `world/server_plugin_multiplayer` (the runner copies
  `tests/ingame/fixtures/server_plugins/` into the game dir; build `example-terrain` and copy its library
  there first).

## UI: GPUI inside the game

Menus can be written with GPUI, Zed's UI framework: a declarative tree of
`div()`s with flexbox layout, styles, hover and focus states, and animation.
GPUI runs inside the game, with no second window. The game owns the window,
the renderer and the run loop:

- `eternal-ui` gives GPUI an embedded platform (`Application::run_embedded`).
  Each frame the game passes in its input and gets back GPUI's scene as draw
  commands, which become ordinary menu elements for the game's renderer.
- Text is laid out by GPUI but drawn in the Minecraft font, with the game's
  own glyph advances. Font family `Minecraft` draws with vanilla's drop
  shadow; `Minecraft Flat` draws without it.
- Images can stand for game textures: `eternal_ui::sprites::sprite(tag)`
  returns a stand-in image, and the game draws its own texture for that tag
  in its place. Give these images `object_fit(ObjectFit::Fill)`.

The page engine in `pomme-client/src/ui/menu/eternal/page.rs` draws menus
this way: a screen describes itself each frame as a `Page` (sections,
settings rows, buttons, sliders, tabs and a footer), and one GPUI view lays
it out and reports clicks by id. No screen uses it since 2026-12-13, when
Plugins and Zoom's settings moved into Settings as Java-style tabs; it is
kept for menus still to come.

The menus otherwise use the **Java** theme, vanilla's look. The Eternal theme
(a GPUI title screen and menus) has been removed; a saved setting that picked
it now opens the Java theme. The paintbrush button on the title screen still
switches to Pomme's own Pomme and Bedrock themes. There is no narrator.

Gameplay additions, each saved with the other options:

- **Mipmap Levels** (Video Settings, 0 to 4) rebuilds the block atlas when
  Video Settings closes. **Particles** (All, Decreased, Minimal) thins out
  server particles as vanilla's option does.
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
- **Resource pack folders**: a folder in `resourcepacks/` with no
  `pack.mcmeta` holds packs (up to three levels deep). Resource Packs lists
  each folder as a header you click to open; a search opens them all.
- **Key Binds search**: Key Binds opens with its search box focused. Typing
  keeps the binds whose name, category or key holds every word typed
  ("zoom", "inventory", "left shift").
- **Settings > Zoom** and **Settings > Plugins**: see [Plugins](#plugins).
- **Settings, Sodium-style** (`ui/menu/options/video_settings.rs`; Video
  Settings until 2026-12-13): categories down the left side
  (`video_settings/sidebar.rs`, since 2026-12-15; tabs across the top
  before), in groups (Video: General, Quality, Performance, Shaders; Game:
  Controls, Chat, Accessibility, Voice Chat; Client: Plugins, Profiles,
  Updates) and Experimental apart at the bottom. Each category has one of
  vanilla's formatting colours, a strip beside its name, its name in that
  colour while open, and the open category's name over its options;
  Experimental is always red. Experimental holds Generate Distant Terrain.
  Each option a dark row with its name on the left and its value on the
  right, in groups, and the hovered option's description and performance
  impact in a panel beside it. Sliders show their track when hovered.
  Pomme Settings is gone: its Performance, Shaders and Updates pages are
  the last three tabs. Every row runs the handlers the old grid did, so
  saving and effects are unchanged. Tests: `ui/pomme_settings` (every tab),
  `ui/chunk_detail`, `ui/chunk_fade`, `ui/inactivity_fps_limit`.
  - Controls (with Mouse Settings), Chat Settings, Accessibility Settings
    and Plugins (with Zoom's settings) were screens of their own and are
    now tabs, their rows in headed groups
    (`video_settings/settings_tabs.rs`). Options inert in vanilla's
    screens here (High Contrast, Glint Speed, Raw Input and the like) are
    left out, and Accessibility's copies of chat options live only on the
    Chat tab. Anything that opened one of those screens (chat's settings
    link, the title screen's Accessibility icon) opens Settings on its
    tab, and Done returns where Settings was opened from.
  - Options is shorter: Settings... beside Key Binds..., Resource Packs...
    beside Language..., then Credits & Attribution. Key Binds returns to
    whichever screen opened it. Tests: `ui/controls_options`,
    `ui/options_scrollbar`, `player/zoom`, `player/auto_jump`.
  - A slider's track shrinks beside a long name and value ("Max
    Framerate", "Menu Background Blur"), so they never overlap.
- **Trimmed menus**: the title screen has no Minecraft Realms button (the
  buttons below move up), and its Friends, Language and Accessibility icons
  sit in a row under Options... and Quit Game; Options has no Telemetry
  Data or Pomme Settings (Font Settings is at the top of Language's list); the pause menu has no Give Feedback or Report Bugs, and
  Options takes its whole row.
- **Centered pause menu** (`ui/pause.rs` `centered_grid_y`): the Esc
  menu's buttons, and those of its Benchmark screens, sit in the middle of
  the screen with the title above them, where vanilla puts them a quarter
  of the way down.
- **Developer tools**: the pause menu's Benchmark (FPS / frametime, chunk
  loader) only shows with `"dev_tools": true` in the profile's
  `options.json` (`~/.local/share/eternal-client/profiles/default/` on
  Linux). It is off by default and has no button.
- **F3 shows cards** (`ui/eternal_debug.rs`), in place of vanilla's text
  columns:
  - top left, where you are: position, block, chunk, facing, the block
    you're looking at and its state, chunks loaded and drawn, the CPU and the
    window size;
  - down the right, one card each, its accent on its right edge, for the GPU (name, vendor, Vulkan version,
    VRAM used of the driver's budget), memory (the game's own and the
    system's, with a bar), frame rate (now, the last minute's average,
    lowest and highest, the 1% low and a graph of the minute), and the
    network (singleplayer, or the server and your ping);
  - bottom right, under those, the entities loaded: the total, a bar split by hostile,
    passive, items, players and other, and a legend in rows beneath it.
  Memory and the CPU's name are read from `/proc` on Linux (other systems
  show "unknown"). Debug entries switched on in Debug Options still show
  while F3 is closed. Boss bars and the scoreboard sidebar hide while F3 is
  open (`hud.rs`, `debug_screen`), where vanilla draws them under its text.
  Test: `ui/debug_cards`.

- **Language** (Options > Language...): every language the game's assets
  carry, by name and region (`lang_names.rs`). Choosing one reloads the
  text and tells the server, as vanilla does (`ui/menu/options/language.rs`).
- **Right-to-left text** (2026-12-16, `eternal-text/src/bidi.rs`): Hebrew,
  Arabic and Persian draw as vanilla's `getVisualOrder` gives them: Arabic
  letters joined into their presentation forms (lam-alef ligatures too),
  then each line reordered by the Unicode bidirectional algorithm, its
  direction from its first strong character, brackets mirrored. Applied in
  `font_spans`, which every text draw goes through; text with no
  right-to-left character only pays for the check.
- **More video options** (Video Settings > Quality): Smooth Lighting, Leaves
  (Fancy or Fast), Biome Blend, Entity Distance, Weather Radius, Cloud Range
  and Anisotropic Filtering (off, 2x to 16x, used once mipmaps are on).
  Meshing options remesh the world when they change.
- **Settings profiles** (Video Settings > Profiles, `ui/menu/profiles.rs`):
  PvP, Building and Custom. Save Profile keeps the current view, camera,
  framerate and quality options as that profile; Load Profile puts them
  back. PvP and Building start with presets of their own. They are kept in
  `settings_profiles/` in the game folder.
- **Vanilla options import** (`ui/menu/import_vanilla.rs`): the first
  launch, with no `options.json` yet, takes vanilla's `options.txt` (one in
  the game folder, else the vanilla launcher's `.minecraft`): field of view,
  distances, GUI scale, brightness, sensitivity, framerate, quality options,
  sound volumes, language and key binds.
- **Advancements**, in the style of the Better Advancements mod
  (`ui/progress.rs`): a full-screen window with a tab per tree, each tab
  showing how much of it is done. Drag or scroll to look around. Lines
  between advancements turn white once the one they lead to is done.
  Hovering one shows its description, its progress, and which of its
  criteria are met (green) or still to do (red). Test: `ui/eternal_progress`.
- **Friends screen** (`ui/menu/friends_screen.rs`, layout in
  `ui/menu/friends_layout.rs`): a vanilla header/footer screen instead of
  Pomme's overlay, whose tab and remove sprites 26.4 no longer ships. The
  title sits over Friends / Requests / Add Friend tabs, with the list in the
  dark panel and Refresh and Done in the footer. Friends get a search
  field, heads, a coloured status dot with what they're playing (server,
  Realms, hosted world, offline), and Remove on hover, which asks first.
  Requests show Accept / Decline or Cancel on hover. Add Friend says
  whether the request went through. Every tab has an empty state, plus
  sign-in, loading and error states with a button. In test builds,
  `option = { fake_friends = "populated" }` (or `requests`, `empty`,
  `loading`, `failed`) signs the menu in to made-up lists that never touch
  the network. Test: `ui/eternal_friends`.
- **Statistics** (`ui/stats_layout.rs`), vanilla's look with more order:
  vanilla's tab bar (General, Blocks, Items, Mobs) over the dark menu
  backdrop. General opens on a summary: play time (as "12h 34m"), time
  since last death, deaths, total distance travelled, mob and player kills,
  damage dealt and taken, blocks mined and placed, items crafted and jumps,
  each with an item icon. Below it, every general statistic sits in
  sections (Time, Movement, Combat, Containers, Workstations, Interactions,
  Other), two columns on a wide screen. Blocks, Items and Mobs are tables
  with icons and vanilla's column headers; click a header to sort by it
  (most first, least first, then by name again). Counts shorten ("1.2M")
  when the screen is narrow, and long names are cut with their full text
  on hover. Every list scrolls with the wheel or its scrollbar; the wheel
  now reaches Advancements too. Test: `ui/eternal_progress`; layout checks
  `nothing_overlaps_or_runs_off_at_any_size`.
- **Chat extras** (`ui/chat_extras.rs`): a repeated line stacks into one
  with `(x3)` after it; lines can show the time they came; a player's line
  gets their face; right-clicking a line with chat open copies it;
  Ctrl+F searches the chat; the chat and what you sent outlive a
  reconnect. When you die, a line in chat gives where ("You died at X, Y,
  Z in the Overworld"). Test: `ui/eternal_chat`.
- **Chat mentions** (`ui/chat_mention.rs`): a chat line that names you
  (case-insensitive, whole word: "@steve," matches Steve, "Steven" doesn't)
  gets a soft gold tint behind it, in the open chat and the fading HUD
  chat, and plays a quiet `entity.experience_orb.pickup` ping at 25%
  volume, at most once a second. Never for lines you sent (the sender for
  player chat, the `<name>` prefix for system echoes), lines the client
  wrote, action-bar messages, or anything in the first three seconds after
  joining (a server's chat history replay: tinted, silent). Chat Settings
  has Mention Highlight and Mention Sound toggles (on by default). Extra
  keywords are supported by the matcher but have no options field yet:
  `ChatOptions` is `Copy` and Options has no text-field row. Test:
  `ui/chat_mention`.
- **Social Interactions** (`ui/social.rs`, `ui/menu/social_screen.rs`):
  vanilla's screen, opened in game with P (`key.socialInteractions`, in
  Controls > Multiplayer; nothing else uses P). Tabs All (listed players
  from the tab list, you included but without a button), Hidden and
  Blocked, a search box (case-insensitive, focused on open), and per row
  the face, name and a Hide / Show button. A hidden player's player chat
  is dropped client-side (`hides_message`, hooked in `app/core.rs`'s
  `ChatMessage` handler beside the plugin hide); your own lines never are.
  The hidden list lives in memory for the whole run, a disconnect keeps it,
  as vanilla's `PlayerSocialManager` does, and a hidden player who left
  stays under Hidden by the name they had. Left out on purpose: Report
  (needs Mojang's services) and the Microsoft block list, so Blocked is
  always empty ("No blocked players in chat", "Manage with Microsoft
  account"); no account API is called. Servers that chat through system
  messages (Hypixel's lobbies) carry no sender UUID, so nothing hides
  there, as in vanilla. The harness has no second client, so the test uses
  `option = { fake_social_players = 3 }` for made-up rows. Test:
  `ui/social_interactions`.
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
- **Reconnect** (`ui/menu/reconnect.rs`): losing a multiplayer connection
  counts down five seconds and joins the same server again, at most three
  times in a row; Cancel stops the count. A join that failed only offers
  Reconnect. Test: `ui/eternal_reconnect`.
- **Account switcher**: the account screen lists the other signed-in
  accounts as "Switch to ..." buttons, and Add Account signs in another.
- **Server list details**: each server shows its ping in milliseconds by
  the player count, and a server on another version shows which one it
  needs.
- **Crash reports** (`crash_report.rs`): a crash writes
  `crash-reports/crash-<time>-client.txt` in the game folder (version,
  system, the panic and where it happened, and the last lines of the log).
  The next launch opens on a screen saying so, with Copy Report, Open
  Folder and Continue (`ui/menu/crashed.rs`).
- **Resource Packs, easier to read**: solid dark panels with full-size
  descriptions, over a darker background.

Performance and fixes:
- **Greedy meshing (audit 7 item 5): measured, not built** (2026-12-14). A temporary counting pass over the mesher's quads (4 x 16-byte vertices = 64 B a quad; indices are shared) merged coplanar full-sprite quads of equal face, sprite and size, one 16x16-column per scene (bench plains, caves, foliage, ocean plus synthetic mountains, desert, village; no real worldgen, no biome tint, flat sky light, so real light and tint blocks more). Strict equality (all four corners' light, AO and tint identical, same UV orientation) removes only 24% of quads (plains 30, caves 6, foliage 31, ocean 63, mountains 10, desert 18, village 28). Ignoring light, AO and tint it would remove 48%; also ignoring UV orientation (random block rotation of grass, dirt, stone, sand and so on) 72%, so AO/light/tint blocks about 24 points and random rotation about 24 points, 28% never merges. At about 1.25M quads (2.5M triangles) at render distance 32 that is 80 MB of vertices, so strict merging saves roughly 20 MB (about 1.4% of the 1.38 GB peak) and upload bandwidth, with terrain at 0.22 ms on the GPU. Building it: a merge pass in `mesher.rs` plus a tile count per vertex (the 16-byte vertex has no spare bits, so a tile attribute or a wider vertex), `fract()` tiling in the terrain fragment shader (breaking bac75ece's per-vertex `atlas_sprite_uv` resolve), shader-pack vertex and CTM/translucent sort paths, `--mesh-hash` redefined; about 2-3 days for under 2% VRAM: not worth it.
- **Entity animation LOD (audit 7 item 8): measured, not built.** Timed `compute_variant_anim` + `compute_part_transforms_into` per entity (temporary env-gated timer, removed). `eternal_lobby_heavy`: ~0.055 ms per frame (about 5% of a 1.08 ms frame at 923 fps), `_nocull` the same, and every posed entity is within ~15 blocks (0 beyond 32 or 64). `entity_features_mobs`: 0 beyond 32. `terrain_and_entities`: far entities cost 8 ms per 5 s (about 0.002 ms per frame). Far-entity posing is far under the 0.3 ms / 10% bar, so no Entity Animation Detail option.
- **Shadow Updates (audit 7 item 7), kept, default Smart (the user chose it); removed 2026-12-15 with the built-in shader.** Shaders tab option for Eternal Classic/Vivid: Every Frame, Smart (keep the shadow map while the snapped light-space cell, sun direction, terrain mesh revision, moving blocks and foliage tick are unchanged; the cached matrix is translated to the new eye) and Half Rate (also reuse every other frame while the eye drifts under 2 blocks). `native_shader/shadow_cache.rs`; hooks in `shadow.rs`, `native_shader/mod.rs`, `chunk/buffer.rs`. The native map holds terrain only, so entities need no care. Static GPU-heavy views: native shadow 0.30 to 0.01 ms, GPU 1.60 to 1.30 ms, 616 to 751 fps; shader packs not covered (their shadow pass draws entities and has its own matrix). `ETERNAL_SHADOW_STATS=1` logs redraws/reuses. Harness `native_shadow_updates`, script `world/shadow_updates`.
- **Shader-pack shadow culling (audit 7 item 3): tried and dropped.** Honoured `shadowDistanceRenderMul` (terrain reach in `cull.comp`) and `entityShadowDistanceMul` (entity shadow distance), and frustum-culled shadow block entities with the shadow frustum. Complementary Reimagined sets `shadowDistance` 192 and neither multiplier (`shadowDistanceRenderMul` -1, `entityShadowDistanceMul` 1), so the first piece changes nothing for it, and the scenes have few block entities: `perf/eternal_gpu_heavy_pack` pack shadow 0.78 ms and `perf/eternal_shadow_pack` 0.64 ms identical base and head (two runs each), screenshot diffs within base-vs-base noise. Diff kept in `~/.cache/eternal-dev/reverted/shadow_cull.diff`; worth re-applying if a pack that sets the multiplier matters. The terrain shadow cull already skips faces turned from the light and the shadow frustum, so a camera-extruded cull was not attempted.
- **Distant terrain AO, cheaper maths (audit 7 item 6 part A): tried and dropped.** Per-pixel rotation of a constant Vogel disc instead of per-sample `cos`/`sin`/`sqrt`, position rebuilt with one scalar `w` instead of the full mat4, `inversesqrt` for the reach, shared by both blits through a new include. Pixels matched (diffs within base-vs-base noise on `distant_terrain`, `distant_crossfade`, `eternal_native_distant`) but `perf/eternal_gpu_heavy` and `_classic` showed no change (distant 0.20/0.23-0.24 ms and total gpu 0.48/1.61 ms identical, two runs each): the blit is bound by its 20 depth fetches, not ALU. Diff kept in `~/.cache/eternal-dev/reverted/distant_ao.diff`. The half-res "Distant Terrain AO" option (part B) was not started.
- **Front-to-back draw order after the GPU cull (audit 7 item 2): tried and dropped.** Split each arena segment into 4 near-to-far buckets (`cull.comp` appended per bucket, `draw_indirect` drew bucket by bucket across arenas). On `perf/eternal_gpu_heavy*` (perf profile, one run each) the terrain stamp went 0.24 to 0.23 and 0.24 to 0.21 ms, the native G-buffer 0.72 to 0.73 and 0.62 to 0.65 ms, the pack G-buffers 1.40 to 1.38 and 1.29 to 1.29 ms: within noise, so the draw order is not what early-Z is waiting on here. Diff in `~/.cache/eternal-dev/reverted/cull_order.diff`.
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
- **Distant Terrain AO option (audit 7 item 6 part B): tried and dropped.**
  A Video setting with High / Low (8 of 16 samples) / Off for the distant
  blit's AO. With distant terrain filling the view, High to Off saved only
  0.04 ms (vanilla) and 0.05 ms (Classic), Low 0.01-0.02 ms: the AO is a
  small part of the 0.20 ms `distant` stamp, which is mostly the terrain
  draw. Not worth a setting. Diff kept outside the repo.
- **Unfocused FPS** (Video Settings, `ui/menu/unfocused_fps.rs`): Off, 15,
  30 or 60. A windowed or borderless window without focus draws at most that
  many frames (never raising a lower limit); focus returns it to Max
  Framerate at the next frame. Scripts and benchmarks are never throttled
  (`attended`). Test: `ui/unfocused_fps` plus unit tests for the settings
  round trip.
- **No GPU idle-waits for skins and heads** (`renderer/util.rs`
  `Retired`): when a player leaves, a skin is replaced, or a menu's player
  heads change, the old textures used to be freed by waiting for the GPU to
  finish everything queued (`wait_idle`), stalling the CPU and then leaving
  the GPU with nothing to draw. They now wait out the frames in flight and
  are freed then, with no wait. A leaving player's skin was also freed while
  frames in flight could still draw it; that can't happen now.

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
  - World text (`world_text.rs`): each letter is 4 vertices drawn through
    a fixed index list, where it was 6 vertices; the same triangles in the
    same order, a third less to write and upload. The lists are kept
    between frames, where they were built from empty and grew, copying
    themselves, to megabytes each frame.
  - Signs (`sign_text.rs` `SignLayouts`): each sign face's lines are wrapped
    and measured once and kept, and laid out again only when its text or
    block changes, where every line of every sign was each frame.
  In a heavier test hub (`perf/eternal_lobby_heavy`: 128 holograms, 128
  armored player-model NPCs, 64 minion stands with heads, 64 items, 50 item
  frames, 25 signs and 25 banners), these last three took it from 693 to
  1,053 fps (1% lows 435 to 556).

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

- **Entity Culling** (Video Settings > Performance, on by default) hides
  mobs the terrain hides: first sections the occlusion walk can't see, then
  rays from the eye to each entity's box through solid blocks, cached per
  entity and rechecked a few dozen a frame
  (`pomme-client/src/app/phases/entity_culling.rs`). Glowing entities and
  shadow passes still draw them.
- **Block-face culling**: each section's solid and cutout quads are sorted by
  facing (`renderer/chunk/face_groups.rs`), and `cull.comp` skips the groups
  that face away from the camera across the whole section, as Sodium does.
  About a third fewer triangles reach the GPU.
- **Shared quad index buffer**: sections store no indices. The mesher lays
  each section's vertices out four to a quad in draw order, and every draw
  reads one shared `0 1 2 2 3 0` pattern buffer
  (`renderer/chunk/quad_indices.rs`), as Sodium does. An arena drops from
  176 MB to 128 MB, and uploads carry no index bytes.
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
- **Singleplayer render distance** follows the slider in game: the embedded
  SteelMC server starts with its cap at 32 and its worlds' view distance
  (now atomic, a small patch in `third_party/SteelMC`) tracks the client's,
  as vanilla's integrated server does. Eternal ships its own updates, so
  the vendored SteelMC carries this patch; keep it when updating SteelMC.
- **Generate Distant Terrain** (Video Settings > Performance, on by default;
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
  - Left: a thin band of sky colour where the chunks end and distant
    terrain begins under Complementary.
  - Test: `world/shaderpack_distant`: a tower past render distance 2 must
    show with distant terrain on (`differ_screenshots` on the `on` and
    `off` shots).
- **Third-person camera** (F5): it stops where vanilla's does, 8 rays from
  the eye against block shapes with no minimum distance, so backing into a
  wall no longer puts it inside the wall (`update_third_person_distance` in
  `renderer/mod.rs`). Glass, panes, bars and powder snow don't stop it, as
  in vanilla. Pulled in so close that it would sit inside your head, your
  model isn't drawn. In first person, the body's held items aren't drawn
  either; the hand draws them.
- **Faster joins**: a server's address is looked up once, its SRV and A
  records at the same time, and reused for 60 s, so a join from the server
  list (which just pinged it) needs no DNS. The version probe and the login
  connection open together. Each server's protocol is remembered for the
  rest of the run, and quick play reads it from the saved list, so a
  rejoin needs no probe. IPv4 and IPv6 addresses race 250 ms apart instead
  of each waiting out a 5 s timeout. The connection to Mojang's session
  server opens as the join starts, so authentication doesn't pay for its
  handshakes (`net/resolve.rs`, `net/connection.rs`, `net/session.rs`).
  Chunk packets get four times the per-frame budget behind the loading
  screen. The log says "Joined in N ms" when the world appears.
- **Chest items**: trapped, ender and copper chest items (every weathering
  stage, waxed or not) drew nothing in hand, in the hotbar and inventory,
  dropped, or as a falling block or block display. Pomme baked one chest
  item mesh, in the normal texture. Now every chest item gets the mesh in
  the texture its item definition names, Christmas included
  (`world/block/chest_items.rs`, hooked in `world/block/model.rs`; the block
  model in `Renderer::block_model`). Placed chests already drew right.
  Tests: `chest_items` unit tests, `blocks/chest_variants`.
- **Placing a block dips the hand**: vanilla's `FirstPersonHandsAndItems`
  (`player/hand_height.rs`). A use that places a block (or any use in
  creative, and every item use) drops the held item and raises it again
  over three ticks, with the swing. A newly selected item now lowers the
  old one and raises itself, where Pomme swapped it on the spot. The tick
  runs in `app/core.rs`; the renderer draws the visible stacks lowered by
  `inverseArmHeight` (`held_item.rs`, `hand.rs`). Tests: `hand_height`
  unit tests, `player/place_block_swing` (shots `rest`, `swing`, `rising`,
  `settled`).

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
- **Entity Texture and Model Features** (`renderer/optifine_entity/`, `renderer/pipelines/entity_renderer/features.rs`): resource packs' OptiFine-format entity features, as the ETF and EMF mods read them, in our own code. Random textures (`optifine/random/entity/**`, `optifine/mob/**`): numbered alternatives and `.properties` rules on name, biome, height, profession, colour, baby, health, moon phase, day time, weather, size and block; each mob's pick is seeded by its UUID and made when it spawns or changes, never per frame. Emissive `<texture>_e.png` layers drawn full-bright (suffix from `optifine/emissive.properties`). Custom models (`optifine/cem/<entity>.jem`, `.jpm` part files) replace or attach to vanilla parts by name, with their own texture. A direct submodel's inverted `translate` is measured from the feet and a deeper one's from its parent's pivot (boxes sit on the part's own pivot); a part keeps its place when its parent moves, `headwear` splits the hat off humanoid heads, vanilla poses apply as the change from vanilla rest, and layers such as sheep wool keep vanilla transforms. Animations in `.jpm` part files run before the model file's own; animation `tx ty tz` follow Fresh Animations' frame per depth; alias names cover the horse (`neck`, `mouth`, legs, chest) and cat tail; `emf/cem` is read too; variables `pos_*`, `rot_*`, `frame_time`, `frame_counter`, `rule_index`, `wraprad`/`wrapdeg` (and `is_in_lava`, `is_on_shoulder`, `is_tamed`, `player_pos_*` read as 0). Checked against Fresh Animations (cow, pig, sheep, chicken, zombie, skeleton, creeper, villager, wolf, cat, horse) with animations running; FA+Player: player expressions get `is_jumping`, `move_forward`/`move_strafing`, `is_swinging_*_arm`, `is_using_item`, `is_blocking`, `is_holding_item_*`, `is_right_handed`, `is_crawling`, `is_gliding`, `is_swimming`, `fluid_depth_up`, `is_in_gui`, `is_first_person_hand` and `nbt()` (held item, flying, sleeping), filled for the local and remote players by a hook in `in_game.rs`; before, every line using one was dropped, so only idle played. `is_climbing` reads false and remote players' movement is approximated. A model with no geometry no longer crashes the client (`rhi/vulkan` buffers are at least 4 bytes). `.jem` `animations` (OptiFine's expression language: entity variables, `var.*`/`varb.*` per entity, `rx`..`sz`/`visible`, functions and boolean operators) are compiled once at load and run after vanilla's pose, only for models that have them (`optifine_entity/anim.rs`). Settings > Quality: "Custom Entity Models" and "Random/Emissive Entity Textures", both on; without such a pack nothing extra runs. Not covered yet: `visible_boxes`, animations in `.jpm` files, `day_time`/`pos_*` and similar variables, `sprites`/`baseId`, random models, emissive overlay layers, block entities and players. Tests: `entities/etf_random_textures`, `entities/etf_emissive`, `entities/cem_model` (fixture pack `eternal_entity_features`), `perf/entity_features_mobs`.
- **Lighting, water and menus, faster** (2026-12-13): a sea's water that shows no face skips its tint, heights and light (an ocean column meshes in 0.85 ms, was 3.6). A section whose translucent quads all lie flat in one plane (a calm sea's surface) is never re-sorted (`order_free` in `translucent_sort.rs`); it used to re-mesh for each block the camera moved. The light engine's maps use their own quick hash (`world/light/fast_hash.rs`), and a one-block section finds its sky sources from its edges: chunk-load light takes 10–28 µs a column, was 30–57 (`--cpu-bench light`). Smooth lighting reads each neighbour's state once. Options, server list and profile saves go through a writer thread (`ui/menu/disk_writer.rs`, flushed at exit); the Profiles tab no longer reads its files every frame, and the server list no longer copies every favicon every frame. Nothing looks different: the mesh hash is unchanged, and tests compare old and new light, sources and ambient occlusion on random worlds. Still on the main thread: the world list's region scan, the resource pack folder rescan, the keyring read on the account screen.
- **Batched block entities** (Enhanced Block Entities style, our own code): chests, shulker boxes, banners, decorated pots and old-asset signs are kept per chunk column (`world/block_entity_render.rs`). A column's list is rebuilt only when one of its block entities, or the block one stands in, changes (`BlockEntities::stamp`), when its light changes (a new light `Arc`), or when resources reload. Each frame checks each section's visibility (occlusion, the frustum, 64 blocks) and fills in only lids, banner sway and pot wobble. Without a shader pack each part is an instance of the entity pipeline, grouped by texture: a few dozen draws for any number. In a field of 2,900 (`perf/eternal_block_entities`): 504 to 1,312 fps, 1% lows 350 to 635, GPU block-entity time 1.21 to 0.08 ms. Far patterned banners can differ by a few pixels from the old path (coplanar layers). `ETERNAL_BE_UNBATCHED=1` or the harness's `block_entity_batching = false` draws the old way (`blocks/eternal_block_entity_batching`). Also drawn this way (`world/block_entity_render_more.rs`, `world/block_entity_client.rs`, `renderer/block_entity_model_more.rs`), where the client drew nothing before: placed skulls and heads (all 7 kinds, floor and wall, player-head skins from the profile, dragon jaw and piglin ears moving while powered), the bell body (swings on its block event), the lectern's book, the enchanting table's floating book (turns to the nearest player within 3 blocks), and the conduit (shell, or cage, scrolling wind and eye when active). Campfire items draw through the item renderer (`app/phases/campfire_items.rs`). The mesher no longer draws skull and conduit block models as cubes. Conduit particles (nautilus, our port of vanilla's fly-towards particle) fly from the frame blocks and from its target to it; the open eye shows at 42 frame blocks and, as in vanilla, always faces the camera. Placed, held, worn, dropped and framed heads with a profile skin draw translucent, as vanilla does, so the hat layer's part-clear pixels show (batched path; the unbatched path and shader packs stay cut-out). The bell's swing is checked by a right click. Test: `blocks/eternal_block_entities_more`.
- **Walls of item frames and display furniture** (`renderer/pipelines/item_entity/draw_memo.rs`, `item_entity.rs` `order_by_mesh`): each frame's and display's item model, tints and mesh, and each block display's model, are resolved once and kept until the packs or head skins change, instead of every frame. Cut-out item copies upload grouped by mesh, so a wall of frames is a few instanced draws instead of two per frame. In `perf/eternal_frames_paintings` (1,024 frames with maps and items, 34 paintings, 256 holograms, 256 displays): 72 to 80–90 fps, 1% lows 65 to 72–80; the GPU's entity pass went from 0.42 to 0.14 ms. Building the frames' draws still costs about 5 ms a frame there: the next thing to find.
- **Mannequins** (`entity/mannequin.rs`): 26.x mannequins were not drawn at all. They now draw as players, with their profile's skin (textures, id or name) or the nil profile's default skin, their shown model parts, and their description ("NPC") under their custom name within 10 blocks. Test: `entities/eternal_mannequins` (its setup step still needs a fix).
- **Connected Textures** (Settings > Quality, on by default; `renderer/chunk/ctm/`): resource packs' OptiFine-format connected textures (`assets/<ns>/optifine/ctm/**/*.properties`): ctm, ctm_compact, horizontal, vertical, horizontal+vertical, vertical+horizontal, top, random, repeat and fixed, with matchTiles, matchBlocks, connect, faces, heights and weight. Overlays (`overlay`, `overlay_ctm`, `overlay_random`, `overlay_repeat`, `overlay_fixed`) draw an extra quad where a neighbour in the face plane matches `connectTiles`/`connectBlocks`, with `layer`, `tintIndex`/`tintBlock`, faces, heights and biomes (`ctm/overlay.rs`, `renderer/chunk/mesher/ctm_extras.rs`); `biomes=` is checked against the registry's biome names; the 17-tile `overlay` layout follows OptiFine's published overlay template (single edges, edge pairs and triples, all four, lone corners; opposite pairs take two tiles; a corner tile only when neither adjacent edge is set, which is our reading); `innerSeams` is read, but its exact meaning isn't documented, so ours may be inverted. Emissive Textures (Video Settings > Quality, on): `optifine/emissive.properties` `suffix.emissive` gives a block sprite `x` with an `x_e` sprite an extra full-bright quad (`ctm/emissive.rs`); items and entities not yet. Test: `blocks/eternal_ctm_overlay`. Tiles go into the block atlas, and the mesher's per-face lookup uses tables built per block state. **Connected Glass** (on by default): glass, stained glass and tinted glass join up, using 47 tiles made at load from the loaded glass texture (no Mojang art shipped), so the frame only runs around the outside; a pack's own rule wins. Panes join too: a wall's outer ends show the frame, and stacked panes drop the edge strips between them, so no line shows across a tall wall. Panes and iron bars now hide the faces where they meet, as vanilla does. Meshing glass costs about the same with it on as off (neighbours are read once per block). Tests: `blocks/eternal_connected_glass`, `blocks/eternal_connected_textures` (pack `eternal_ctm`); bench `mesh/glass` vs `mesh/glass_unconnected`.
- **Menus never block the frame** (`ui/menu/bg_load.rs`): the Singleplayer world scan, the account keyring read and a pre-read of the resource pack folder run on a worker thread, polled each frame; the world list shows "Loading..." meanwhile, and an empty result still goes to Create New World. The resource pack catalog's disk work runs on the worker too (`FolderScan::run` in `resources/packs/sources/folder.rs` reads every `pack.mcmeta` into plain data), and the main thread only builds the packs from it: 300 packs cost about 0.09 ms on the main thread instead of about 2 ms warm, far more cold. The favicon/face atlas swap retires the old texture instead of waiting for the GPU to go idle. The camera keeps its frustum planes and view-effect matrix while their inputs don't change, and third-person camera rays read each cell once and stop at the nearest hit so far.
- **Framed maps, faster** (`renderer/pipelines/map.rs`, `non_living.rs`, `renderer/mod.rs`): the 5 ms a frame that walls of item frames cost was framed-map quad building. Each map's framed quads (picture and on-frame decorations) are kept in map space and only moved under each frame's pose; the quad and vertex lists keep their capacity between frames. `perf/eternal_frames_paintings`: 77 to 186 fps, 1% lows 62 to 140. Pixels match.
- **Coloured chat in the launcher's game log** (`ui/chat_log.rs`, `eternal-launcher/src/mc_codes.rs`): chat lines are logged with their colours and styles as legacy `§` codes (`§x§R§R§G§G§B§B` for hex colours), and the launcher's log view draws `§`/`&` codes, `§x` hex and `§#`/`&#RRGGBB` as colours, bold, italic, underline and strikethrough, with the codes hidden. Search and copy see the plain text.
- **Async Particles** (Settings > Performance, on by default; harness option `async_particles`; `particle/asynch.rs`, `world/chunk/mirror.rs`): the 20 Hz particle tick (motion, collision, lifetime, light) runs on a rayon worker that builds the next particle list beside the last finished one, in the same order. Frames draw the last finished tick, interpolated as before, and hold at tick end if the worker runs late. Collision and light read a `ChunkMirror` (shared handles to the columns near particles), so chunk updates never race with it. Spawns still queue on the main thread. Quads and vertices are built in parallel into reused buffers. With 14k particles the main-thread cost drops from about 3.7 to 0.5 ms a frame (`perf/eternal_particles` vs `eternal_particles_off`: fps 1379 to 2757, 1% low 237 to 578). Particle light lags real light changes by up to one tick. `particle_probe.rs` logs main-thread particle ms at debug level.
- **Audit 5 renderer fixes** (`dyn_light.glsl`, `gui_item_scratch.rs`, `menu_overlay.rs`, `distant/gpu.rs`):
  - Dynamic lights are uploaded camera-relative (`CameraUniform::with_dynamic_lights`, once a frame) and the shader compares squared distance to the radius, taking the `sqrt` only inside it. Same values as before. `perf/eternal_dynlights_many` (headless, tiny scene): Fancy 7054 fps, terrain 0.09 ms, before and after, so no measurable gain there; kept because it is free.
  - The GUI item pass reuses its collections (`GuiItemScratch`) instead of a `HashSet`, UV map and bake list a frame. A chest of 27 glinting items plus hotbar (`perf/eternal_enchanted_chest`): 6745 fps before, 7028 after (noise level); the glint re-bake costs about 0.01 ms of GPU there, and the glint is drawn from the model's own UVs, so a 2D overlay could not match vanilla pixel for pixel. Enchanted icons still bake every frame, as in vanilla.
  - No more `wait_idle` mid-frame for glyph page growth (copy on the frame's encoder, old pages retired), the GUI item atlas (same-size atlas is reused with every slot stale; a new size is cleared on the encoder and the old one retired) and leaving the spider effect (targets retired). Tests: `ui/obfuscated_cjk_title` (grows 32, 64 layers), `items/eternal_atlas_retarget`, `player/spectator_effects`. Entity-outline and post-effect resize only run after the swapchain-recreate wait, so they stay.
  - **Frames in flight** stay at 3 (`MAX_FRAMES_IN_FLIGHT`): 2 was measured and dropped. `perf/eternal_shadow_pack` 1% low fell from 260 to 210-229 fps, `perf/eternal_lobby_heavy` was flat and `perf/uncapped` mixed.
  - The distant terrain quad arena starts at 64 MiB and doubles (copied on the frame's encoder, old buffer retired) when half full or a section waits, up to the old `min(512 MB, VRAM/8)`. `world/distant_crossfade` settles at 128 MiB, so about 384 MiB less video memory there; the eviction behaviour at the cap is unchanged. It was already not allocated while distant terrain is off.
- **Smooth fishing hook** (`entity/non_living.rs` `tick_fishing_hook`, `app/phases/fishing_hook.rs`): the bobber eases over 3 ticks to server moves, as vanilla does, and runs vanilla's client-side hook physics (flight, splash, bobbing, drag) between packets; bites and hooked entities stay with the server. The first-person line's rod end uses the FOV option (not the sprint-changed FOV) and the swing, as vanilla does. Test: `player/eternal_fishing_smooth`.
- **Server transfers and cookies** (`net/cookies.rs`, `app/mod.rs` `transfer`): the client follows the server's `transfer` packet (game and configuration phases) as vanilla 1.20.5+ does: it leaves, reconnects to the new host:port with the Transfer handshake intent through SRV/DNS and the normal session join, and carries its cookies over. `store_cookie` is kept (max 5 KiB) and `cookie_request` is answered from them in login, configuration and game; before, `transfer` and `store_cookie` were ignored, so hubs that move players this way (Minekeep's "Sending you to ...") left them stuck. Test: `net/eternal_transfer`.
- **The net thread never waits on the game thread; chunks parse off-thread** (`net/level_shape.rs`, `net/chunk_wire.rs`): the connection's event queue is one unbounded FIFO (was bounded at 256), so a main-thread freeze can't stall the net thread and its keep-alive replies. Chunk flow is paced by counting queued columns: past 256 waiting, `ChunkBatchReceived` asks for 1 chunk per tick. Chunk columns are parsed on the net thread and ride inside the same ordered `ChunkLoaded` event; the dimension's height is published with its `DimensionInfo` event, so a respawn followed by chunks parses with the new dimension. The worst main-thread drain in a 921-chunk join went from 1–2.5 ms to 0.5–0.8 ms. Movement, tick end, pong, acks, clicks, chat and teleport accepts are unchanged. The log file defaults to `info,pomme_client=debug` (`RUST_LOG` overrides), and the per-edit remesh line is `trace`.
- **Resource reloads off the main thread** (`renderer/async_reload.rs`): toggling a pack or a server pack arriving builds the block models and atlas on a worker while the game keeps drawing; the longest one-frame stall in the test pack went from about 580 to 335 ms (language, audio and the GPU swap are still on the main thread). A server pack's `SuccessfullyLoaded` goes out only after the swap, and packets wait until then (keepalives keep flowing). Skin, font and shader-pack changes retire old GPU resources through `util::Retired` instead of waiting for the GPU to idle. Shader-pack programs compile on a worker; the world draws without the pack (sky only) until they're ready.
- **Window icon** (`app/window_icon.rs`): a user icon at `~/.local/share/eternal-client/icon.svg` (kept out of the repository) is installed as the menu entry's icon by `scripts/install.sh`, which also renders `icon.png` for the game window. The game window carries the app id `eternal-client` on Linux so docks match it to the menu entry.
- **Place sounds for every block, mining chips** (`player/place_watch.rs`, `particle.rs` `add_crack_effect`): placements the client can't predict (stairs, slabs, logs, doors, beds, signs, replaced grass or snow, items named apart from their block) play their place sound when the server's block update lands in the clicked or placed cell (or the other half), once, until 10 ticks after the ack; fluids and fire are skipped, and a predicted placement never doubles. Mining throws vanilla's hit particles each tick. Tests: `blocks/place_sounds`, `blocks/break_effects`.
- **Per-server protocol from the server's own complaint** (`net/protocol_hint.rs`, `app/rejoin.rs`): when a proxy says "Incompatible client! Please use 26.4" (also "Outdated client/server", or a bare "Please use 1.21.4"), as system chat or as a kick in any phase, the client records the named protocol (a range's upper end, a list's highest) for that server's address (and a transfer's target) in `server_protocols.json`, and rejoins once with it ("Rejoining as 26.4 for this server…"). Later joins use it without probing; a later message overwrites it; a 60 s guard stops loops. The status ping still asks as 26.3. Tests: `net/eternal_version_hint_chat`, `net/eternal_version_hint_kick`.
- **Near plane, FPS card, creative catalog**: the camera's near plane is vanilla's 0.05 (was 0.1): sprint-flying at FOV 110 widens the view to about 139 degrees, and at 0.1 the near plane's corners cut through a wall or ceiling you're pressed against and showed what was behind (x-ray at the screen edges). Ultrawide screens still clip slightly, as in vanilla. Tests: `world/fov_sprint_fly_xray`, `world/near_plane_xray` (harness option `fov`). The FPS card counts its title row in its height, so the graph stays inside. The creative tabs add vanilla's component items (rockets of flight 1–3, ominous bottles, potions, splash and lingering potions, tipped arrows) and 145 missing plain items in vanilla order (`ui/creative_firework`). Still missing: enchanted books, goat horns, suspicious stews, and 26.4 items the 26.3-generated registry lacks (ice ball, frostbite egg, brittle ice, icicle, ice crystal, dry grass, packed-ice and snow brick sets, calcite stairs/slabs/walls/bricks).
- **Singleplayer: unlimited /fill and golems.** The integrated SteelMC server raises the `max_block_modifications` gamerule from vanilla's 32768 to the maximum for any world still holding the default (`raise_fill_limit` in `pomme-singleplayer/src/lib.rs`, run when a world opens); another value the player set is kept. A 3.5-million-block `/fill` takes about 4 s on the server tick. SteelMC had no golems, so it carries a patch: `entity/entities/mobs/golem` (iron, snow and copper golems: standing, wandering, damage, NBT; the iron golem fights back) and golem spawning in `CarvedPumpkinBlock.on_place` (`behavior/blocks/vegetation/golem_pattern.rs`, vanilla's pattern search in every orientation). Not done: the summoned_entity criterion, dispenser pumpkins, village, snowball, melting and copper-sorting AI. Keep the patch when updating SteelMC. Tests: `cargo test -p steel-core --lib -- golem pumpkins_complete`, in-game `world/golems_singleplayer`.
- **Block ambient effects, water splashes, model shading** (`world/block/animate.rs`, `particle/water.rs`): the client's random block-animation pass now acts: fire and soul fire crackle and smoke, torches smoke and flicker (soul torches with the soul flame), lava pops and rumbles, flowing water burbles, lit campfires crackle and throw embers; level event 1009 plays the fire extinguish sound. Entering water throws splash and bubble particles at the surface as vanilla's `doWaterSplashEffect` does. 26.4 models' `shade_direction_override` is honoured (fire's flames shade as up, so they're full-bright instead of dull). Not done: drips, underwater particles, campfire smoke, other entities' splashes. Tests: `blocks/eternal_fire`, `world/eternal_fire_singleplayer`, `blocks/eternal_fire_states`, `blocks/eternal_water_splash`.
- **Net stack** (multiplayer-safe, wire bytes identical): server-list pings have a 10 s deadline over resolve, connect, status and pong, then show "Can't connect to server". flate2 is pinned to zlib-rs. In play, outgoing packets are coalesced: the queue is drained and flushed once, never held for a timer; login, config and status still flush per packet (`RawWriter::queue`/`flush`, test `batching_leaves_the_byte_stream_unchanged`). AES-CFB8 decryption is batched through AES-NI (about 103 to 800 MB/s; `net/crypt.rs`); encryption stays serial. `--cpu-bench net_` covers frame split, chunk inflate, small deflate and CFB8. Inflate backends were compared on real chunk packets: zune-inflate and fdeflate are no faster than zlib-rs; libdeflate (C) is about 1.6x faster but saves only ~20 µs a chunk, so zlib-rs stays.
- **Framed maps, 4 vertices a quad** (`renderer/pipelines/map.rs`): map quads are uploaded as 4 vertices and drawn through a repeating index pattern, one index buffer per frame in flight, instead of 6 vertices copied twice. `perf/eternal_frames_paintings` (65,792 map quads a frame) went from about 200–250 to 335–345 fps. A per-section timing of the heavy lobby found about 1.6 ms of CPU a frame spread over entity draw, nameplate text, entity collection and held items, none over 0.3 ms.
- **Protected pack zips** (`resources/pack_resources/zip_repair.rs`): some servers ship packs whose zip end record claims a multi-disk archive with no entries, with zeroed local headers and bogus CRCs and sizes. Vanilla's Java reader trusts only the central directory, so it loads them; when the `zip` crate refuses one, a clean copy is rebuilt beside it from the directory (`<pack>.eternal-repaired.zip`) and opened instead.
- **Configuration phase desync** (`net/connection.rs` `config_sequence`): 16 frames in a row with ids the configuration table lacks (the server is in play while the client waits in configuration) disconnect with a protocol error, as vanilla does on the first, instead of hanging forever; `start_configuration` is logged on the net thread.
- **Held items and world text** (`renderer/held_memo.rs`, `renderer/pipelines/world_text.rs`): mob held and worn items are resolved once per stack and context (capped at 2048, cleared on resource reload) instead of by string every frame; a player head still looks up its skin each frame. World-text vertices are 32 bytes instead of 48 (colour as 16-bit unorm, layer, texture select and light packed in one `u32`). In `perf/eternal_lobby_heavy` the text upload went from 0.20 to 0.13 ms and held-item layers from 0.16 to 0.10 ms of CPU a frame.
- **Light engine lookups** (2026-12-16, `eternal-world/src/light/storage.rs`, `world.rs`): the engine's section layers sit in a slab found through the hash map, with the last section looked up cached, so a propagation step inside one section skips the hash; `set_stored_level` skips re-inserting the section it last marked changed or affected (a position off its section's edges reaches only that section); a block lookup reads through the chunk cache's own handle instead of cloning it. `--cpu-bench light`: a torch placed and broken 230 to 153 µs, glowstone 282 to 188, a roof over the sky 3.07 to 2.26; a join's 49-column light load 7 to 14% faster (plains 1.41 to 1.30 ms, caves 0.63 to 0.55). Light is unchanged: the engine's tests compare it with the old results on random worlds. A Starlight-style rewrite was not done: the client takes chunk light from the server, so it relights only block edits, and a join's light is already about 26 µs a column on the light thread.
- **Terrain quad records** (2026-12-16, `eternal-terrain/src/chunk/mesher.rs` `PackedQuad`, `eternal-render/shaders/terrain_quad.glsl`, `eternal-shaderpack/src/prelude.rs` `pomme_fetch_vertex`): terrain is stored one 56-byte record per quad instead of four 20-byte vertices (80 bytes), 30% less terrain memory in VRAM and in uploads (render distance 32 peaked near 960 MB of arenas; about 270 MB less). What a quad's corners share (sprite and face, block state, tint, face shade) is stored once; each corner keeps its position, block light, ambient occlusion and UV with sky light. The vertex shaders, vanilla's and a shader pack's, read the record from a storage buffer by `gl_VertexIndex` (quad `>> 2`, corner `& 3`), so the pipelines have no vertex attributes for terrain; vanilla binds each arena or moving-block buffer as set 3 (`ChunkPipeline::bind_quads`, one cached set per buffer id, freed 16 frames after its last use), a pack the set 2 arena binding it already had for `at_midBlock`. Checks: the mesh hashes of all four `--mesh-hash` scenes are unchanged (the records decode to the exact old vertices); a unit test packs and decodes a quad; every fixture pack's programs compile; `world/deterministic` screenshots are pixel-identical to the old format, pistons mid-push draw the same. Speed (4K, `perf/eternal_gpu_heavy`, the old and new builds back to back): terrain 3.22 to 1.97 ms and 2.67 to 1.81 ms of GPU time in the two busy views, 221 to 321 fps and 227 to 304 fps; the shader pack scene 15.2 to 16.1 fps.
- **Fast leaves under a shader pack** (2026-12-16, `solid_copy` in `eternal-terrain/src/chunk/atlas.rs`, `MeshSink::sprite_for` in `mesher.rs`): each still leaves sprite (mipped `dark_cutout`) gets an opaque copy in the atlas, `<name>#solid`, its see-through texels dark at full alpha, and Fast leaves draw with it. Vanilla's solid pass ignores alpha, but a pack writes the texture's alpha into its buffers and its composite read the clear texels as sky, so Fast leaves showed white speckles under Complementary (the Performance, Balanced and PvP profiles turn Fast leaves on). Test: `world/shaderpack_fast_leaves` (new `fast_leaves` test option).
- **Shader packs: items and cracks through the pack** (2026-12-16, `PackGeometry::Items` and `DamagedBlock` in `eternal-render/src/renderer/pipelines/shaderpack.rs`, `Geometry::Item` and `DamagedBlock` in `eternal-shaderpack/src/prelude.rs`): dropped and thrown items on the cutout sheet draw through the pack's `gbuffers_entities` (Iris's `ENTITIES` stage), reading `ItemVertex` with the block-entity push block, one draw per run of one tint index so tinted items (leaves, grass, potions, leather) keep their colour (`ItemEntityPipeline::draw_pack`); the block-break cracks draw through `gbuffers_damagedblock` (fallback `gbuffers_terrain`, Iris's `DESTROY` stage) with vanilla's crumbling multiply and depth offset (`BlockOverlayPipeline::draw_pack`, each face's crack UVs moved into one tile). Both now take the pack's lighting, shadows and fog instead of sitting on top of the finished image. Still drawn late over the pack's image: translucent-sheet items, player heads with a skin, item glint, the block outline, name tags, chunk borders, hitboxes, the world border and vanilla clouds, so the full-screen depth copy (`copy_depth_to`) stays. Checks: every fixture pack compiles both programs; `world/shaderpack_items_probe` (now with a leaves item) and `world/shaderpack_crack` pass with Complementary.
- **Client-wide performance audit** (2026-12-13): the GPU frame is 0.04–0.18 ms (terrain largest); a busy HUD (`perf/eternal_busy_hud`) is a 0.12 ms frame; meshing is about 30 µs a section and a 921-chunk join takes 0.9 s; the tab list for 200 players builds in 31 µs (`--cpu-bench tab_list`); the client tick is about 0.3 ms. What's left in busy lobbies is spread over entity draw, nameplates and entity collection, none above 0.3 ms.
- **Equipment breaking** (`app/equipment_break.rs`): broken tools and armour play their break sound and throw five item crumbs, for you, other players and mobs (entity events 47–52, 65 and 68), as vanilla's `breakItem` does. The sound is the stack's `break_sound` (default `entity.item.break`; shields and wolf armour have their own), in the entity's sound category, and a silent entity stays quiet. Test: `items/eternal_item_break`.
- **Modrinth browser** (`modrinth/`, `ui/menu/modrinth/`; Resourcify's idea, our own code, Modrinth only): "Browse Modrinth" on the resource pack screen and "Browse Modrinth Shaders..." on the Shaders tab open an in-game browser with search, sort, category and version filters, a project page (markdown description, gallery, versions), one-click install, and Installed/Update badges from one `version_files/update` call over the local packs' sha1s; an update keeps the pack enabled. Downloads come only from cdn.modrinth.com over https, are capped at 500 MB, checked against the API's hash in a `.part` file and then renamed into the pack folder; all network and disk work runs on workers, and requests carry only `EternalClient/<version>`. `ETERNAL_MODRINTH_API` or the harness option `modrinth_api` points it elsewhere (`fixture` starts a local stand-in). Not done: dependencies, a full-size gallery viewer, "update all". Test: `ui/eternal_modrinth_browser`.
- **Launcher look**: the launcher uses Prism Launcher's dark palette as the user's screenshot shows it (all colours in `eternal-launcher/src/theme.rs`, 4 px flat corners), and shows the user's Minecraft icon from `$XDG_DATA_HOME/eternal-client/icon.png` beside the logo (none if the file is missing; `install.sh` renders it as 8-bit RGBA from `icon.svg`). The icon stays out of the repository. gpui offers no Wayland window icon, so the taskbar takes it from the desktop file through `app_id`.
- **Eternal Client logo** (`pomme-client/assets/gui/title/eternal_title.png`, `eternal-launcher/assets/brand.png`, the user's own artwork): the title screen draws the Eternal Client / Rust Edition logo where vanilla draws `minecraft.png` and its edition strip (`SpriteId::EternalTitle`, embedded as `pomme:gui/title/eternal_title.png`, 1024x256 with the art in the top 176 rows, so vanilla's 44/64 crop fits it exactly; a resource pack can replace it at that id). The launcher shows the wide version top left at 502x106, half its pixels, so it is 1:1 on a 2x display and an even 2x2 average on a 1x one; its left edge lines up with the big button and its top with the account box. The launcher no longer shows the Minecraft icon beside the logo. Tests: `ui/title_screen`, and `LAUNCHER_SHOT_DIR=<dir> cargo test launcher_shot` in `eternal-launcher` (headless, empty data folder, no real account).
- **Launcher game log** (`eternal-launcher/src/log_view.rs`, `log_rows.rs`, `log_search.rs`, `log_style.rs`; Prism's log page as the model, our own code): a virtualised monospace view with one slim toolbar (search with match count and next/previous, level chips with counts, Autoscroll/Wrap/Time toggles, Copy, Clear, Open file). Repeated lines fold into ×N, stack traces group under their line and long ones collapse, warn and error rows get a faint tint and a coloured left bar, chat keeps its § colours, and a "↓ N new lines" pill shows only when scrolled up. Holds 200k lines; Ctrl+F, Esc and Ctrl+C work.
- **Singleplayer saves and /fill speed** (SteelMC patch): `chunk/chunk_map/persistence.rs` `save_all_chunks` keeps up to 64 chunk saves in flight instead of one at a time (writes stay ordered per region). `builtins/fill.rs` runs `/fill` under one gameplay chunk-lookup cache scope and reserves its update list, cutting a 3.5M-block fill from about 4.3 s to about 3 s; results are unchanged (`every_mode_across_chunk_and_section_borders`). Keep both when updating SteelMC. Audit: world create 0.26 s, reopen 20 ms, ~1,700 chunks/s generated, ~80 KB server RSS per loaded chunk; Steel's zstd `.srg` regions aren't vanilla-readable.
- **Server list Refresh freeze**: the Refresh button took the ping results' write lock while the list still held their read lock, so the game waited on itself; the refresh now runs after the guard drops (`ui/menu/servers.rs`). Test: `ui/eternal_server_list_refresh`.
- **Singleplayer /particle, /spreadplayers, /place** (SteelMC patch: `builtins/particle.rs`, `place.rs`, `spreadplayers.rs`, `execution/particle.rs`, `place_args.rs`, `worldgen/template/live.rs`, `ParticleType::options_type_key()`): `/particle` in every vanilla form (no item components), `/spreadplayers` as vanilla's algorithm (a position in a chunk not fully loaded is re-rolled), `/place template` with rotation, mirror, integrity, seed and strict (bundled vanilla templates only). `/place feature`, `structure` and `jigsaw` are registered but fail with vanilla's message, since Steel's worldgen can only write to chunks while they generate.
- **Singleplayer /clone, /fillbiome, /forceload** (SteelMC patch: new builtins, `server/tests/region_commands.rs`, a `CChunksBiomes` packet, `chunk_map/forced.rs` and forced-ticket helpers in the chunk scheduler and ticket storage, `parse_column_pos`): `/clone` in every mode (replace, masked, filtered; normal, force, move; `from`/`to` dimensions) with block entities and vanilla's overlap rule and placement order; `/fillbiome` with `replace` (Steel stores biomes per 4×4×4 cell, so corners round to the cell grid and the count is in cells); `/forceload` add, remove, remove all and query, kept in the world's persistent FORCED tickets. Test: `world/region_commands_singleplayer`.
- **Singleplayer /data and /scoreboard** (SteelMC patch: `builtins/data.rs`, `scoreboard/{display,sync}.rs`, `execution/scoreboard_args.rs`, `steel-protocol` `c_scoreboard.rs`, `NbtPath::try_get`/`remove`/`update` in `steel-utils`, hooks in `run_loop.rs` and `player_admission.rs`): `/data get|merge|modify|remove` on blocks, entities and storage with full NBT paths (players refused, as vanilla); `/scoreboard` objectives, every display slot, scores, `enable` and all operations, synced with vanilla's objective, score and display packets and saved with the world. Stat, health and food criteria are stored but don't update on their own yet. Test: `world/data_scoreboard_singleplayer`.
- **Test lanes** (`tools/ingame-test/src/main.rs`): `INGAME_LANE=<name>` gives a harness run its own worker folders (`target/ingame/workers-<name>/`), so a perf run and a quick run can go at the same time.
- **Memory: oversized maps given back** (`shrink.rs`, one-line `// Eternal:` calls where a column unloads): maps, sets and queues over 6× larger than their contents shrink to 2× headroom (only from 256 capacity up): the light engine, light thread and storage, block-entity maps, translucent sort, occlusion walker and `Game::unload_chunk`'s per-column maps. A render distance 12 → 32 → 12 cycle ends about 12–14 MB lower. Uniform light layers and sections already share one allocation; chat history was already capped at 100.
- **Chunk arena size** (`renderer/chunk/buffer.rs`): vertex arenas are 64 MB (were 128) and compact at 90% fill (was 80%), so render distance 12 holds 192 MB of arenas instead of 256 MB, and VRAM there fell from 658 to 565 MB (peak at 32: 1.44 → 1.38 GB). The arena log lines show vertices in use. Test: `perf/memory_wide` (12 → 32 → 12 with teleports, for memory sampling).
- **Special-model items drawn** (`world/block/special_items.rs`, hooks in `world/block/model.rs` and `item_model.rs`): shulker boxes (all 17 colours, the definition's texture and openness), banners (base colour; pattern layers not yet), the conduit and copper golem statues now draw in the inventory, the hand and on the ground. Upstream never baked a mesh for them, so they were invisible. An unknown special type draws nothing instead of failing its whole definition. Test: `items/eternal_shulker_icons`.
- **Click hashes checked against vanilla** (`net/translate/item_hash_vanilla.rs`, `pomme-item/src/components/forms.rs`, `player/click_sync.rs`): the `HashedStack`s in `container_click` match vanilla 26.4's for ~125 GUI-style stacks (styled names and lore, custom model data, tooltip display, profiles, custom data, attribute modifiers, potions, banners, trims), computed by a Java harness on the real jar. `can_break`, `can_place_on` and `lock` had no hash form and now do. A server's slot, cursor or content update within 1.5 s of a predicted click is counted and logged ("server answered a predicted click"); scripts can `expect = { container_corrections = 0 }`. Test: `items/eternal_click_hashes`.
- **Custom animations** (Animatica-style, our own code; `renderer/custom_anim/`): OptiFine's `optifine/anim/**/*.properties` (`from`, `to`, `x`, `y`, `w`, `h`, `tile.N`, `duration.N`, `interpolate`, `skip`, `speed`). Block-atlas targets copy the frame into the sprite's atlas rectangle each tick, with mips; entity and other standalone textures loaded through `load_entity_texture`/`load_asset_texture` update in place. They stop on resource reload. Video Settings > Custom Animations (on by default). Test: `blocks/eternal_custom_anim` (pack `eternal_anim`).
- **Long option values** (`ui/menu/options/video_settings.rs`): a value too long for its row (a shader pack's file name) drops `.zip` and is cut with an ellipsis instead of drawing over the option's name.
- **Dynamic Lights** (LambDynamicLights-style, our own code; `renderer/dynamic_lights.rs`, `app/phases/dynamic_lights.rs`, `shaders/dyn_light.glsl`, one-line hooks in `camera.rs`, `map.rs`, `renderer/mod.rs`, `in_game.rs`, `entity/mod.rs`): the nearest 64 light sources within 160 blocks (held and dropped light items by their block's emission, lava buckets, blaze rods, burning and glowing entities, blazes, magma cubes, glow squids, swelling creepers, primed TNT, lit furnace minecarts, players) ride on the camera uniform, and the terrain and entity vertex shaders raise block light to `level - distance`. No re-lighting or re-meshing; light passes through walls, as in the mod. Settings: Dynamic Lights Off/Fast/Fancy (default Fancy; Fast refreshes other sources twice a second) and Entity Dynamic Lights. Test: `world/eternal_dynamic_lights`.
- **More Culling, the rest** (our own code; `renderer/chunk/leaf_culling.rs`, `renderer/cull_options.rs`, `app/phases/more_culling.rs`, `app/phases/beacon_beam.rs`, hooks in `mesher.rs`, `non_living.rs`, `sign_text.rs`, `renderer/mod.rs` `box_occluded`, `in_game.rs`, `core.rs`): Leaf Culling has modes Off, Depth (default), Check (a face goes only when the leaf in front and the block behind are both leaves) and Fast (every leaf-against-leaf face); old `true`/`false` settings load as Depth/Off. Beam Culling builds the end-gateway beam in 16-block runs and skips those outside the view or behind terrain; Sign Text Culling skips text whose face points away; Frame Culling skips paintings' back and edge faces from inside and occluded item frames' contents; Weather Culling skips rain and snow columns the occlusion graph hides. Culled and unculled shots of the same scenes are pixel-identical. Not done: scaffolding (its holes show the shared faces); the client draws no beacon beams yet. Tests: `blocks/eternal_leaf_modes`, `eternal_more_culling`, `eternal_more_culling_beam`, `eternal_more_culling_weather`; `perf/*_nocull` comparison scenes.
- **Shader packs: clouds and holograms** (`shaderpack/custom_textures.rs`, one-line hooks in `renderer/mod.rs`, `COPY_DST` on the swapchain depth in `rhi/mod.rs`): the `cloudHeight`, `eyePosition`, `relativeEyePosition` and `previousCameraPositionInt` uniforms are set; a pack's `texture.noise` and `texture.<stage>.<sampler>` images load, and `noisetex` repeats, so Complementary's volumetric clouds show. World text (text displays, name tags, sign text) draws after the pack's final pass, depth-tested against the pack's depth copied into the swapchain depth. The shadow camera's snap remainder is computed in f64, so it holds its precision far from the origin (`shadow_matrices`, test `shadow_snap_keeps_its_precision_far_out`). Vanilla-style clouds through `gbuffers_clouds` aren't drawn yet. Test: `world/shaderpack_complementary` (needs a local Complementary zip, gitignored).
- **TTF fonts in pure Rust, more item-model cases** (`ui/font.rs`, `world/block/item_model.rs`): resource packs' TTF font providers rasterize with `ab_glyph` (no FreeType, no feature flag; the `ttf-fonts` feature and `freetype-rs` are gone), following vanilla's `TrueTypeGlyphProvider` size, oversample, shift and skip, unhinted. The item-model combination cap is 8192 (was 256), so a definition with hundreds of `custom_model_data` cases (servers' GUI icons) draws each case's own model. Tests: `ui/eternal_ttf_font` (pack `eternal_ttf_font`, Montserrat, OFL), `items/custom_item_models`.
- **Better Grass** (LambdaBetterGrass-style, our own code; `renderer/chunk/better_grass.rs`, one-line hooks in `mesher.rs`, `atlas.rs`, `chunk/mod.rs`): grass, mycelium, podzol, dirt path and nylium show their top texture on a side face where the same block lies diagonally below (Fancy) or on every side (Fast); snowy grass sides turn to snow beside snow; plants beside a snow layer or block get a flat snow layer in their cell. Honours `optifine/bettergrass.properties` (switches and `texture.*` overrides already in the atlas). A per-face texture substitution with a per-state flag table, so other blocks pay one lookup. Video Settings > Better Grass Off/Fast/Fancy (default Fancy; harness option `better_grass`). Test: `blocks/eternal_better_grass`.
- **Memory: idle staging, sound cache, heightmaps, uniform sections, GPUI off** (`renderer/chunk/buffer.rs`, `audio/pcm_cache.rs`, `world/chunk.rs` `HeightmapKind::is_read`, `pomme-protocol/src/section.rs`, `pomme-client/Cargo.toml`): chunk staging slots (4 × 12 MB) drop to 1 MB after 8 s without uploads and regrow before a batch needs them; decoded sounds live in a 48 MB LRU that never evicts a buffer a source still plays; only the two heightmaps the client reads (`MotionBlocking`, `MotionBlockingNoLeaves`) are kept; a list-palette container checks every 16 changing edits whether it became uniform and drops to a single value (2 KB a section); GPUI (`eternal-ui`), which no screen uses, is an optional cargo feature, off by default.
- **Custom Item Textures** (CIT Resewn-style, our own code; `world/block/cit.rs`, hooks in `resources/resource.rs`, `world/block/{mod,model,render_assets}.rs`, `renderer/chunk/atlas.rs`, `entity_renderer.rs`, `net/connection.rs`, `app/core.rs`, the menu): OptiFine `optifine/cit` and `mcpatcher/cit` rules for items (`texture`, `model`, `texture.<layer>`), armor and elytra, matching `items`, `damage` (ranges, percent, `damageMask`), `stackSize`, `enchantmentIDs`/`Levels`, `nbt.display.Name`/`Lore` and other `nbt.*` against `custom_data` (also Hypixel's `ExtraAttributes` form), with `pattern:`/`ipattern:`/`regex:`/`iregex:`, `hand` and `weight`. A matching stack draws a generated item definition or equipment asset baked at reload, so tints and display transforms carry over. Not yet: `type=enchantment`, cube block items. Video Settings > Custom Item Textures (on). Test: `items/eternal_cit` (pack `eternal_cit`).
- **Render Scale, VSync modes** (`renderer/world_scale.rs`, `shaders/world_upscale.frag`, `renderer/vsync_mode.rs`, `rhi/vulkan/swapchain.rs`, small hooks in `renderer/mod.rs`, `in_game.rs`, the menu): Video Settings > Quality > Render Scale (50–150%) draws the 3D world, shader packs included, into its own image that is bilinearly upscaled (4-tap average above 100%) before the HUD, text, menus and post effects draw at native size; Upscale Sharpening adds our own GLSL implementation of AMD CAS (MIT). At 100% there is no extra image or pass. VSync is Off (Immediate), Mailbox or On (FIFO), each falling back to what the device offers; old `true`/`false` load as On/Off. The GPU cull pass (0.01 ms at render distance 12 on a 7900 XTX) beats a CPU frustum test (~34 µs before upload), so GPU culling stays. Tests: `world/render_scale`, `perf/eternal_lobby_heavy_scale{50,75}`, `perf/eternal_shadow_pack_scale{50,75,100}`.
- **Chunk grid leak fixed** (`world/chunk.rs` `ChunkGrid::remove`; an upstream bug worth sending back): `remove` only freed a column still in range of the view center, but on a teleport the server moves the center first and then forgets the old columns, so those columns' chunk data stayed alive until another column happened to map to the same slot of the 257×257 grid. Now a slot is emptied whenever it holds exactly that column. Live 2048-byte section storages in `perf/memory_wide` went from growing 5k → 69k to following what is loaded (5.7k at the end); RssAnon peaks at ~450 MB at render distance 32 and ends ~340 MB after the 12 → 32 → 12 cycle.
- **Shader pack settings** (`shaderpack/settings.rs`, `ui/menu/shader_settings.rs`, small edits in `shaderpack/{options,properties,preprocess}.rs`, hooks in `ui/menu/{mod,options}.rs`, `options/video_settings.rs`, `app/core.rs`, `renderer/mod.rs`, `in_game.rs`): "Shader Settings..." on the Shaders tab opens the pack's own options screen. Options come from the pack's GLSL (`#define` toggles, `// [a b c]` value lists, `const` options), layout from `shaders.properties` (`screen`, `screen.<name>`, columns, `sliders`, profiles) and labels and tooltips from `lang/en_US.lang`. Changed values show gold; right click resets one, Reset All clears them. Values save to `shaderpacks/<pack>.txt` in OptiFine's format (non-default only, unknown lines kept), and Apply or Done rebuilds the pack once. Test: `ui/eternal_shader_settings`.
- **Shadow-pass face culling** (`renderer/chunk/shadow_light.rs`, `cull.comp`, `FrustumData` gains a trailing `light`, one-line hook in `renderer/mod.rs`): a shader pack's shadow cull skips, for the opaque layer, the axis face groups turned away from the light (recovered from the shadow view-projection); the unaligned group and the cutout layer, which casts through its holes, always draw. In `perf/eternal_shadow_pack` (Complementary) GPU time fell 1.69 → 1.51 ms and fps rose 12–22%, 1% lows ~45%; `world/shaderpack` shots are identical. Measured and left alone: re-sorting translucent sections by remesh shows no consistent frame spikes (`perf/eternal_translucent_walk`), and 64 dynamic lights cost terrain ~0.03 ms (`perf/eternal_dynlights_many`). `frame_times` report lines now include the max frame time.
- **Singleplayer: simulation distance, pause, threads, idle dimensions** (`pomme-client/src/singleplayer.rs`, `app/mod.rs`, `app/core.rs` `simulation_distance()`, `pomme-singleplayer/src/lib.rs`; SteelMC `World::{simulation_distance,set_simulation_distance}`, `World.empty_time`, `Server::{set_paused,is_paused}`, `eternal_options::lower_worker_priority`, `ChunkTicketStorage::should_keep_dimension_active`): the integrated server follows the Simulation Distance option, live, instead of the render distance (Steel sends no packet for the change, so the client's own copy stays at the login value). It freezes while a pausing screen is open (pause menu, F3+Esc, options from it), skipping whole ticks and owing none on resume; unlike vanilla it doesn't save on pause. One local player gets 1 packet worker, 1 chunk encoder and 2 `server-worker` threads (about 24 fewer threads on 32 cores), and the `rayon-gen` workers run at nice 5 on Linux. As vanilla's `ServerLevel.emptyTime`, a dimension with no keep-active ticket for 300 ticks stops ticking entities and block entities (weather, time, scheduled ticks and chunks still tick). Region files already close when their last chunk unloads (test `region_closes_once_its_last_chunk_is_released`). Test: `world/pause_singleplayer`.
- **Singleplayer natural mob spawning, zombie, skeleton** (SteelMC patches: `entity/natural_spawner/{mod,caps,placement}.rs`, a call after the chunk tick in `World::tick_game`, `steel-registry/build/biomes.rs` `extract_natural_spawns` reading 26.x's `minecraft:gameplay/natural_mob_spawns` attribute; `mobs/hostile/{zombie,skeleton,sun_burn}.rs`, `ai/goal/ranged_bow_attack.rs`, exported `FleeSunGoal`/`RestrictSunGoal`): vanilla `NaturalSpawner` with per-category caps (`max × chunks / 289`) and per-player caps, the spawn-state count, three pack walks per chunk with vanilla distance, placement, light and collision checks, creatures every 400 ticks, `spawn_mobs`/`spawn_monsters` respected; only entity types Steel implements spawn. Zombie: melee, 5% babies, armour and the odd sword or shovel, burns in daylight without a helmet. Skeleton: bow attack (approach, strafe, 20-tick draw, 20/40-tick interval), flees the sun, spawns with a bow. Loot from the vanilla tables. Not yet: spawn costs and structure spawn lists, husk/drowned, reinforcements, door breaking, the skeleton's melee fallback, the bow-draw animation, helmet wear. Tests: `cargo test -p steel-core --lib -- natural_spawner`, `world/natural_spawn_singleplayer`, `world/zombie_attack_singleplayer`.
- **Singleplayer creeper, spider, enderman** (SteelMC patches: `mobs/hostile/{creeper,spider,enderman}.rs`, `ai/goal/mod.rs` exports `GoalControls` and `LeapAtTargetGoal`; client `entity/mod.rs` `is_climbing`, harness `lit`/`climbing`/`creepy` expects): creeper 30-tick fuse with vanilla's swell goal (starts within 3 blocks, cancels past 7 or out of sight), synced ignite/charged data, power-3 (6 charged) mob explosion honouring `mobGriefing`, falls add to the fuse, gunpowder from loot. Spider climbs walls through the synced climbing flag, is hostile only in the dark, leaps, and pushes straight at a target it can't path to (Steel has no wall-climber navigation). Enderman: vanilla's stare test with the carved-pumpkin exception, creepy and stared-at flags, teleports when hurt, in water or rain, dodges projectiles, takes and places `enderman_holdable` blocks under `mobGriefing`. Not yet: cat/ocelot avoidance, lingering clouds, flint-and-steel ignition, lightning charging, cave spider, jockeys, the enderman anger timer. Tests: `cargo test -p steel-core --lib -- creeper:: spider:: enderman::`, `world/{creeper,spider,enderman}_singleplayer`.
- **Chunk buffer growth without GPU stalls** (`renderer/chunk/buffer.rs` `Garbage` queue and `retire_garbage`, `quad_indices.rs` `ensure` returns the old buffer): growing the section meta, order, visibility, indirect and quad-index buffers no longer calls `wait_idle`; the old buffers and cull bind groups are freed `MAX_FRAMES_IN_FLIGHT` frames later. `DrawList::bind` also retires its old bind group instead of freeing it while a frame in flight could still use it. The stall measured ~20 µs on an idle GPU, so the win shows only under heavy GPU load (shader packs). RADV exposes no transfer-only queue family unless `RADV_PERFTEST=transfer_queue`, so uploads stay on the graphics queue (they cost ~0 ms). Test: `perf/eternal_grow_distance`.
- **Movement parity: lava, fluids, spectator, powder snow** (`physics/movement.rs`, `physics/movement/parity_tests.rs`, `physics/corrections.rs`, `net/environment_wire.rs` `gameplay_flag`, one-line hook in `app/core.rs`): matched to vanilla 26.4's bytecode. Lava travel (`travelInLava`), jumping in any fluid (`getFluidsToJumpIn`), per-fluid currents with `gameplay/fast_lava` scales, no fluid when a nearby column is unloaded, vanilla's minimum-push rule (also used by boats and items), Dolphin's Grace drag 0.96, the block speed factor after every move, `jumpOutOfFluid` only when jumping or swimming, spectator noclip, vy −0.1 over unloaded chunks, leather boots climbing powder snow, and stuck speed in cobweb, berry bushes and powder snow. The world border already collided. A new `position_corrections` counter and harness expect shows the server corrected nothing. Round 2: Levitation, Slow Falling's gravity cap (0.01 while falling) and fall-distance reset, lava halving fall distance, inside-block effects swept along each axis of every move (a fast cobweb crossing still slows), powder snow's 0.9-high shape while falling, and a passenger's `onGround=false`. Not yet: these effects while riding. Harness expects `position_mark`, `position_since_mark`, `position_min`/`position_max`. Tests: 14 tick-by-tick `parity_tests`, `player/eternal_fluid_parity` (vanilla server: lava, water, powder snow, a 40-block slow-fall drop, levitation, zero corrections).
- **Combat feedback: hurt and death sounds, hit particles, freeze and spyglass overlays** (`app/combat_sounds.rs`, `app/combat_effects.rs`, `particle/combat.rs`, `ui/camera_overlays.rs`, small hooks in `net/entity_wire.rs`, `app/core.rs`, `ui/hud.rs`, `menu_overlay.rs` `CameraTexture`, `player/interaction.rs`): servers send `damage_event`, not a sound, so the client now plays vanilla's hurt sound itself: players by the synced damage type's `effects` (hurt, on fire, drown, freeze, berry bush), about 85 mob kinds from a table of 26.4 `SoundEvents` with vanilla volumes, pitch `(r − r) × 0.2 + 1` as `handleDamageEvent` does; death sounds the same way. Animate actions 1 and 2 give crit and enchanted-hit bursts, entity event 60 the death poof, event 17 a firework blast. The powder snow outline (ticks frozen / 140) and the spyglass scope with 0.1 FOV draw; using a spyglass now actually starts. Round 2: the `#minecraft:no_hurt_sound` damage types are skipped; the rocket's `fireworks` component colours the burst, fades to its fade colours and plays blast or large blast (near/far) and twinkle (star and creeper shapes draw as a ball, no trails); a nausea overlay (`nausea.png`, alpha with a green tint, not vanilla's additive blend or projection spin); an optional Low Health Warning edge vignette under Accessibility, off by default. Tests: `combat/hurt_sounds`, `combat/freeze_scope`, `combat/firework_burst`, `combat/crit_poof_lowhealth` (vanilla server; burst and poof screenshots checked, the low-health vignette not seen; particle scripts set `deterministic = false`).
- **Faster visibility walk, glyph lookups, hashed maps** (`renderer/chunk/occlusion_graph.rs` `SectionVis`/`WalkGrid::mask_at`, `ui/font.rs`, `world::light::fast_hash` made `pub(crate)`, `world/chunk.rs`, `translucent_sort.rs`, `entity_renderer.rs`): the cave-culling walk finds each column's visibility sets with one fast-hash lookup per column instead of a SipHash lookup per section (cpu-bench: rd8 1.64 → 0.99 ms, rd32 ~45 → 30 ms, rd12/16 neutral; a unit test checks it against a plain HashMap walk on random graphs). `GlyphMap::glyph_in`, hit for every character drawn or measured, checks an ASCII table first. Chunk light data, translucent sorts, entity mobs and player skins use the fast hasher.
- **Cull counts only with F3 open** (audit 8 V6; `renderer/chunk/buffer.rs` `set_cull_stats`, hooks in `renderer/mod.rs` and `in_game.rs`): the GPU cull's per-frame count readback (F3's section and triangle counts) is skipped while F3 is closed; the test harness keeps it unless `ETERNAL_NO_CULL_STATS` is set. Water re-sorts only when a translucent segment changed (`water_dirty`) and reuses its scratch Vecs. `perf/eternal_grow_distance` view c 4248 → 7796 fps (pass 1 4746 → 5670), other views flat.
- **Name tags off screen** (`app/phases/nameplate_cull.rs`, hook in `in_game.rs`): an entity whose box (grown half a block, plus a block of margin) is outside the frustum shows no name tag and its scoreboard line isn't formatted, as vanilla extracts name tags only for entities that pass `shouldRender`.
- **Hi-Z occlusion culling, measured and not built** (audit 7 item 4, 2026-12-14): the camera cull already drops sections outside the frustum or behind the cave-visibility graph and skips faces turned away; the vanilla terrain pass is 0.21–0.22 ms GPU in `perf/eternal_gpu_heavy` views a/b (0.05 ms in the glass view), below the 0.3 ms bar where a depth pyramid could pay for its own passes. Nothing was added.
- **Mip chains on every core** (`renderer/chunk/atlas.rs` `build_mip_chain`): each sprite's mips and animation frames are built with rayon and copied in sprite order, so the atlas bytes are unchanged (test `mip_chain_bytes_do_not_depend_on_threads` against the old sequential build). The main-thread atlas step on a reload went from ~70 to ~21 ms with vanilla textures and from ~400–480 to ~100–190 ms with a 64x pack. Sprite decode was already parallel and the block cache parses in 1.3 ms, so they stay; model baking (60–130 ms) shares a cache and stays sequential. Cold start is ~0.9 s.
- **Beacon, grindstone, loom, cartography and mount screens** (`ui/workstation.rs`, `ui/mount.rs`, `player/menu_click.rs` `ContainerKind`s, pomme-protocol `GamePacket::SetBeacon` and `ContainerPacket::MountScreenOpen`, hooks in `in_game.rs`, `core.rs`, `net/handler.rs`): beacon power buttons for levels 1–4 with the secondary upgrade, payment slot and `set_beacon`; grindstone with vanilla's error mark; loom with the scrolled pattern grid (vanilla's `no_item_required` list or the pattern item's), `container_button_click` selection and flat dyed-banner previews; cartography table with the scaled, duplicated and locked frames (no map pixels: the client keeps no map data there); the horse, donkey, mule, llama, camel and nautilus inventory from `mount_screen_open` with saddle, armour and chest slots and the mount's portrait. Plain clicks are predicted; shift-clicks on beacon, loom, cartography and mount wait for the server. Tests: `blocks/eternal_{grindstone,loom,cartography,beacon,mount_inventory}` (vanilla server).
- **Server packets that were ignored** (`net/misc_wire.rs`, `net/bundle.rs` `BundleAssembler`, `world/server_state.rs`, `app/phases/leash.rs`, `app/phases/server_events.rs`, `block_overlay.rs` `draw_all`, `item_model.rs` compass, `ui/chat.rs`, hooks in `core.rs` and `in_game.rs`): `bundle_delimiter` bundles are released whole in one frame, so spawned entities don't pop in with defaults; other players' block cracks (per breaker, expiring as vanilla) draw alongside ours in one batch; leashes are 24-segment ribbons with vanilla's alternating shades; `custom_chat_completions` feed chat tab completion with vanilla's matching; `player_look_at` turns the camera; `set_default_spawn_position` points compasses at the world spawn; `change_difficulty` shows in F3; `select_advancements_tab` opens that tab. `game_rule_values` and `server_data` are stored only: in 26.4 neither carries reduced debug info, immediate respawn or a secure-chat flag. Not yet: compass wobble and lodestone/recovery targets, the fence knot model, the difficulty button. Tests: `entities/eternal_bundle_armor_stand`, `world/eternal_server_state` (harness steps `break_progress`, `leash`).
- **Single-biome tint fast path** (`renderer/chunk/mesher/uniform_tints.rs`, `// Eternal:` hooks in `mesher.rs`): when every biome cell a column's Biome Blend can read is one biome, grass, foliage, dry foliage and water tints are computed once per column instead of blended per face (swamp grass, which varies by position, still blends). Mesh hashes are identical; unit tests put one different cell at every corner and Y edge of the kernel's reach at radius 0, 2 and 7 and check the slow path takes over, and one just outside keeps the fast path. `--cpu-bench mesh`: foliage at blend 7 9.8 → 1.6 ms, plains at blend 2 1.36 → 0.56 ms. `POMME_BENCH_BLEND=<r>` sets the radius for benches and mesh hashes.
- **Create World: Superflat, structures, bonus chest, hardcore** (client `WorldGenOptions` in the world sidecar `opts`, `singleplayer.rs`, the World tab; `pomme-singleplayer` `LaunchOptions.world`; SteelMC `eternal_options.rs`, the login hardcore flag in `player_lifecycle.rs`, spectator after a hardcore death in `respawn.rs`, a structures switch in `worldgen/generator/vanilla.rs`, `world/eternal_bonus_chest.rs` from `world/spawn.rs` on first spawn): World Type toggles Default/Superflat (vanilla's default flat preset), Generate Structures and Bonus Chest work, and Hardcore sends the hardcore flag so the client's hardcore hearts and death screen show. Large Biomes and Amplified aren't offered: Steel's overworld generator is transpiled from the default density functions only. Tests: `world/superflat_singleplayer`, `world/hardcore_singleplayer`, `cargo test -p pomme-singleplayer superflat`, Steel `eternal_bonus_chest`.
- **Books, lectern and code of conduct** (`ui/book.rs`, `ui/code_of_conduct.rs`, `app/phases/book.rs`, pomme-item `components/books.rs`, pomme-protocol `GamePacket::EditBook` and the `code_of_conduct`/`accept_code_of_conduct` config packets, `// Eternal:` hooks in the net, input and screen files): `open_book` opens the written book view (page counter, page buttons and keys, click events `run_command` with vanilla's confirm for permission commands, `change_page`, `open_url` through the link prompt, `copy_to_clipboard`, hover tooltips); a book and quill opens the editor (1024 characters and 14 lines a page, 100 pages, signing with a 15-character title) and sends `edit_book`; the lectern shows the book with Done and Take Book, its page synced through container data and buttons; the code of conduct prompt (Acknowledge/Disconnect, "don't show again") remembers the text's Java `hashCode` per server in `servers.json` (`acceptedCodeOfConduct`). The code of conduct has unit tests only. Tests: `ui/book_view`, `ui/book_edit`, `ui/lectern` (vanilla server).
- **Singleplayer villagers and trading** (SteelMC `entity/entities/mobs/passive/villager.rs` and `villager/` with `trades.json` flattened from vanilla 26.4's trade sets by `gen_trades.py`, `CMerchantOffers`, `SSelectTrade`, `MerchantKind`, `// Eternal` hooks in `java.rs`, `player_handlers.rs`, `kind.rs`, `menu/mod.rs`, `entity/mod.rs`): villagers stroll and look, take a profession from a workstation within 8 blocks, sync profession/type/level so clothes render, save `VillagerData`, `Offers` and `Xp` as vanilla does, and trade through the client's merchant screen: two trades a level, XP and level-up at 10/70/150/250, restock once a game day. Skipped: trades that need item modifiers (enchanted, maps, dyed, potions, stews), gossip and demand pricing, beds and schedules, breeding, raids, the wandering trader, biome villager types. Tests: `world/villager_trading_singleplayer`, Steel `cargo test -p steel-core --lib villager`.
- **ingame-test: clean saves per script** (`tools/ingame-test/src/main.rs` `run_script`): the worker's `saves` folder is emptied before every script, so a world left by an earlier script (cheats off, a newer `last_played`) can't sort ahead of the `fresh` fixture and turn its commands into "Unknown command". Particle scripts must also set `deterministic = false`: the default hold clears and skips particles.
- **Placement and use prediction** (`player/interaction/placement_state.rs`, one-line `// Eternal:` hooks in `player/interaction.rs`, `ultra_warm` set in `app/core.rs`, harness `expect block` `state = "k=v,..."`): the client predicts the state vanilla's `getStateForPlacement` picks for stairs (facing, half, corner shape), slabs (half, merging into a double), logs and pillars (axis), doors and beds (both halves, door hinge), fences and panes (connections), chests (single or double, partner flipped), signs (rotation or wall), buttons and levers (face), plus axe stripping, shovel paths, flint and steel and water/lava buckets (waterlogging; no water in ultra-warm dimensions). When unsure it predicts nothing and waits: walls, hanging signs, copper scraping and waxing, reshaping neighbours, doors near redstone. Tests: 14 unit tests, `blocks/eternal_place_prediction` (vanilla server, states checked with replies held and after, zero corrections).
- **Singleplayer Nether mobs** (SteelMC `entity/entities/mobs/hostile/{zombified_piglin,ghast,piglin,magma_cube}.rs`, `objects/projectiles/large_fireball.rs`, one-line `// Eternal` hooks in `mobs/hostile/mod.rs`, `objects/projectiles/mod.rs`, `entities/mod.rs`): zombified piglins (fire immune, golden sword, neutral; hurting one angers every one in follow range for 20–39 s), ghasts (float to random points, charge 20 ticks, shoot a fireball that explodes with power 1 and fire, does 6 direct damage and can be hit back), basic piglins (melee, peaceful to players in gold armour, 20% babies) and magma cubes (sizes 1, 2, 4, jumping, touch damage, splitting into 2–4 smaller cubes), spawning from the Nether biomes' lists. Not yet: piglin bartering, crossbows, hoglins, zombification, universal anger, the ghast's ±4 block target height check. Tests: Steel `mobs::hostile`, `large_fireball`; `world/nether_mobs_singleplayer`.
- **Legacy biome sky colours** (`net/legacy_biome_colors.rs`, a hook in `net/environment_wire.rs` `environment`): a pre-26 server behind a proxy (seen on Woodbreakers after the lobby moved the player there) sent 72 biomes and a dimension type with no `minecraft:visual/sky_color` or `fog_color` attributes, so the sky read the attribute default, black. When neither the dimension type nor any biome sets one of sky colour (dimensions with weather only), fog colour or water fog colour, each biome gets its legacy `effects` colour, or the pre-26 overworld sky from its temperature, fog `#C0D8FF`, water fog `#050533`. A 26.x server that sets them is never changed. The first biome's keys are logged on each dimension, for the next black-sky report. Tests: 4 unit tests (plains' old sky `#78A7FF`).
- **Build speed** (2026-12-14; `pomme-client/build.rs`, `.cargo/config.toml`, `[profile.perf]` in `Cargo.toml`): the build script tracks every shader include from the folder listing (`dyn_light.glsl` was missing, so editing it alone rebuilt no shader), compiles the 88 shaders on up to 8 threads and re-deflates block data only when its JSON is newer. The parallel compiler frontend is on (`-Z threads=8`, nightly): pomme-client from scratch 44.2 to 37.0 s with 8 jobs, an edit-rebuild 4.8 to 4.6 s, lowest free memory 21.8 to 21.5 GB. `[profile.perf]` (release with 16 codegen units and line tables) is for benchmark builds only; compare a perf build only with another perf build. The installed release keeps `codegen-units = 1`, measured 3-20% faster in benches. Tried and dropped: `split-debuginfo = "unpacked"` for dev (edit-rebuild 4.4-4.6 s either way). For renderer, UI or multiplayer work, `cargo check -p pomme-client --no-default-features --features test-harness` leaves out the integrated SteelMC server (singleplayer); a recheck after an edit takes about 2 s.
- **Build tuning and PGO** (`scripts/install.sh`, `scripts/pgo.sh`, `just pgo`, `[profile.pgo]` in `Cargo.toml`, `llvm-tools` in `rust-toolchain.toml`, `INGAME_TEST_CLIENT` in `tools/ingame-test`): `ETERNAL_NATIVE=1 ./scripts/install.sh` builds with `-C target-cpu=native` in `target/native`; it's off by default because measured it gave no frame-rate gain and meshed glass ~20% slower. `just pgo` builds an instrumented client, trains it headless on `perf/uncapped`, `perf/eternal_lobby_heavy`, `perf/pgo_worldgen` and `--cpu-bench mesh`, and rebuilds with the profile and fat LTO into `target/pgo` (~25–30 minutes; `PGO_SKIP_TRAIN=1` reuses the profile). PGO meshed 15–20% faster (foliage 1.19 → 0.98 ms, plains 574 → 475 µs); frame rates in the GPU-bound perf scenes showed no clear change, so the install doesn't use it. Flags go through `CARGO_ENCODED_RUSTFLAGS` because the repo path has a space. `INGAME_TEST_CLIENT=<bin>` runs the harness against another client binary.
- **Audit 5, CPU side** (2026-12-14): (1) *Frame pacing*: advancing `last_frame` to the target time and a 50 us `PR_SET_TIMERSLACK` were tried and reverted: Linux's default slack is already 50 us, and headless `perf/eternal_capped_144` (new; `max_framerate` 144, vsync off) read 144.0 fps with 1% low 97.3 and worst frame 11.4 ms before, 95.5 and 10.8 ms after, so no gain. Windows needs nothing: std's `sleep` uses a high-resolution waitable timer there. The `frame_times` report line now also gives the interval's standard deviation (`sd`). (2) *Chunk packets on tick frames*: holding chunk and block packets in an ordered queue once the 3 ms chunk budget is spent on a frame that owes a tick (entity packets passing, everything else draining it first) was tried and reverted: an A/B of the same build with it on and off, two runs each, showed no consistent gain (`perf/eternal_grow_distance` worst frames 38.6/16.4 ms on against 14.3/17.1 ms off; `eternal_lobby_heavy` and `terrain_and_entities` within noise). (3) *`LivingEntity` 3136 -> 1168 bytes* (test `living_entity_size`): the ender dragon (1336 B), illusioner, boat, armadillo, warden, creaking, panda, copper golem, wither, guardian, allay, axolotl and sniffer sounds sit behind `entity::rare::Rare<T>`, a boxed state that reads as its default until written, so call sites are unchanged; `equipment` is a boxed slot array. Bee, fox and goat stay inline (12, 12 and 8 bytes: a box saves nothing). All 67 `entities/*` scripts pass. (4) *Mesher snapshot* (`mesher.rs`): the 3x3 columns and light are `[Option<_>; 9]` indexed `(dx+1)*3+(dz+1)`, and biome climates a flat table by id (`climate_table`). `--mesh-hash` is unchanged; `--cpu-bench mesh`, two runs each, base then head: caves 1.16 to 1.13 ms, foliage 1.16 to 1.12 ms, glass 1.90 to 1.80 ms, flat foliage 826 to 780 us, plains and ocean within 1% (2-5% faster where it moved). (5) *Preview round trip* (`pomme-singleplayer/src/terrain.rs`): a direct palette conversion was written and tested equal to the wire round trip, but measured 14 us a section against 1-4 us for the round trip (steel's writer packs whole words), so it was reverted.
- **Shader packs: terrain tangents and sprite centres** (`shaderpack/prelude.rs`, terrain and water vertex prelude): `at_tangent` (each face's increasing-U direction, w=1) and `mc_midTexCoord` (the centre of the sprite's atlas rect; approximate for partial-UV quads) are fed instead of zeros, so Complementary's nether portal parallax (mat 30020) samples inside its sprite and no longer vanishes depending on view angle. Holograms (a named marker armor stand and a `text_display`) drew in all 9 angles with and without the fix. Test: `world/shaderpack_holo_portal` (9 angles, shaders on and off).
- **F3+B hitboxes and Targeted Entity** (`entity/hitbox_debug.rs`, `DebugHitboxes` action, small `// Eternal:` hooks in `in_game.rs`, `renderer/mod.rs`, `chunk_borders.rs`, `eternal_debug.rs`, `catalog.rs`, `non_living.rs`): F3+B toggles vanilla's `EntityHitboxDebugRenderer` lines (white box, position point, red eye slice for living entities, blue 2-block view line, ender dragon parts, painting and item frame boxes) within 96 blocks, with "Hitboxes: shown/hidden" in chat; the F3 card shows the targeted entity's position and registry id. Unlike vanilla, invisible armor stands, display entities and area effect clouds get lines too, so a server's holograms can be told apart; other invisible entities (players, mobs) stay hidden as in vanilla. Not yet: vehicle passenger boxes, item entities, the local player in third person. Test: `ui/eternal_hitboxes`.
- **Shader packs: item entities** (`// Eternal:` hook in `renderer/mod.rs` after `pack.draw_final`): dropped and thrown items (`item`, `snowball`, and holograms built from them) weren't drawn at all with a pack on; they now draw over the pack's final image against its copied depth with vanilla lighting, as hologram text does, until a `gbuffers_*` path exists. Every other hologram kind (non-marker and small armor stands, invisible slimes and bats, area effect clouds, stacked lines, `text_display` backgrounds, shadow, billboards, scale 8) drew correctly in day, night, rain and under a roof. Known differences: big text crossing the cloud slab is cut by the pack's clouds; names seen through a roof are brighter than without a pack. Tests: `world/shaderpack_items_probe`, `world/shaderpack_holo_variants`, `world/shaderpack_holo_sky`, `world/shaderpack_holo_sky2`.
- **Key Binds search and shader keys** (`ui/menu/keybind_filter.rs`, `ui/menu/shader_keys.rs`, `app/phases/shader_keys.rs`, `renderer/pack_status.rs`, small `// Eternal:` hooks in `catalog.rs`, `options.rs`, `ui/menu/mod.rs`, `renderer/mod.rs`, `in_game.rs`): a search field under the Key Binds title filters live by binding or key name (case-insensitive; headers only with a match; the header is 22 px taller than vanilla). A "Shaders" category, as Iris has: R reloads the pack from disk ("[Shaders] Reloaded shaders" or the compile error in chat), K toggles shaders keeping the pack selected, O opens Video Settings on the Shaders tab; active only with no screen or text field open. Tests: `ui/eternal_keybind_search`, `world/eternal_shader_keys`, 5 filter unit tests.
- **Fresh Animations + FA+Player fixes** (`renderer/optifine_entity/rot.rs`, `root.rs`, hooks in `features.rs`, `cem.rs`, a forward-parent guard in `entity_model.rs` `compute_part_transforms_into`, `anim.rs`): `rot_x`/`rot_y` were passed in degrees and wrapped at ±180, so FA's `yaw_speed`/`pitch_speed` clamps saturated and a turn across the wrap was a full revolution in one frame (the "seizure" when turning); they're radians now and `rot_y` is continuous across the wrap. FA+Player's `root` part (tilt and lift of the whole player while walking and sprinting) was an orphan, so none of it applied; parentless parts now hang from `root` when a model has one, and top-level translations keep the model origin. Not reproduced: the floating hat layer (the harness skin has no hat) and "two cubes in the chest". Tests: `optifine_entity` unit tests (35), `entities/cem_model`, `entities/etf_emissive`.
- **Shader packs: late-pass depth right way up, and break cracks** (`copy_depth_flipped` in `renderer/rhi/vulkan/mod.rs`, used by `shaderpack.rs` `copy_depth_to`; a `block_overlay_pipeline.draw_all` call in the late pack branch of `renderer/mod.rs`): packs render bottom-up as OpenGL does (only the final pass flips Y), but `depthtex0` was copied into the swapchain depth as-is, so text, name tags, `text_display`s and item entities drawn after `draw_final` were depth-tested against a vertically mirrored scene. Holograms were cut in the shape of the grass and trees below them, worst at the edges and up close (reported on MineKeep). The copy now reverses the rows (one mirrored `vkCmdBlitImage`, nearest filter, where the device can blit D32 depth, checked once at device creation as `DEPTH_BLIT` in `rhi/vulkan/context.rs`; otherwise one `vkCmdCopyImage` region per row. The per-row copy alone had doubled the shader-pack frame's encode time, 0.39 → 0.78 ms, and cost about 8% fps in `perf/eternal_shadow_pack`; the blit brings it back to 0.45 ms). The block-break crack overlay, never drawn with a pack, now draws in the late pass. Tests: `world/shaderpack_holo_mirror` (text high on screen over leaves close below; a block in front still hides it), `world/shaderpack_crack`.
- **GPU-bound benchmark scenes** (`perf/eternal_gpu_heavy`, `perf/eternal_gpu_heavy_pack`): render distance 32, Distant Terrain 64, Render Scale 150% (the option's top), forest, hills, river and clouds, VSync and frame limit off; three 8 s windows (along the land, down a slope, and straight down through 20 stacked stained-glass panes). Base (df09cc2c) numbers on a 7900 XTX: vanilla 1940/1790/2430 fps, 1% low ~415 fps, encode 0.11 ms, gpu 0.49/0.54/0.40 ms (terrain 0.23 + distant 0.20; the glass view is mostly translucent 0.17) so the GPU is the bottleneck but only at ~0.5 ms, since vanilla is cheap on this card; with Complementary 320/315/83 fps, 1% low 157/156/65, encode 0.84-0.98 ms, gpu 3.1/3.2/12.0 ms (gpu wait 1.7-9.7 ms), clearly GPU-bound. `PackRenderer.gpu_timer` and `run_full_screen` stamps (`pack shadow/prepare/gbuffers/deferred/water/composite`) exist in `shaderpack.rs`; `render_pack_world` lends the renderer's timer to the pack, so the `gpu` breakdown lists them. Complementary in view A: shadow 0.78, gbuffers 1.41, deferred 0.13, water 0.28, composite 0.46 ms; in the glass view the water stage is 9.4 ms.
- **Enabled resource packs survive restarts** (`ui/menu/pack_memory.rs`; `restore_resource_packs`/`remember_resource_packs` in `app/core.rs`, hooked in `configure_resources` and `complete_resource_selection`; a `resource_packs` field in the options): upstream kept the selection only as process-local `PackId`s, so every launch started with all packs disabled. The enabled packs (not server packs) are saved by location id (`file/<name>`), low to high, as vanilla's `resourcePacks` option does, and enabled again at startup at their default edge; a missing one is logged and skipped (and dropped at the next save). The in-game harness takes a script-level `options_json`, the options file a script starts with. Tests: `ui/eternal_pack_memory`, 2 unit tests.
- **Custom-model variables settle on first sight** (`renderer/optifine_entity/settle.rs`, a hook in `anim.rs` `apply`): Fresh Animations snaps its smoothed `var.*` copies of height, speed and turn to the entity only while `age < 9`; ours started at 0, so a model first drawn later (the local player on the first F5, a mob back in view after 2 s or more) played a landing squash and wrong jump amplitude for about a second. Before such a model's first frame its steps run 12 quiet frames of 0.1 s with the same inputs (few and long, since a crowd coming into view settles at once). FA+Player's other inputs were logged per frame for sprint, jump, sprint-jump and a fall, and match OptiFine's units and signs; the user's running and jumping report is not yet reproduced beyond this. Tests: 2 unit tests, `entities/cem_model`, `entities/etf_emissive`, `blocks/eternal_custom_anim`.
- **Client Sort, fewest clicks** (`ui/sort_plan.rs`, called from `item_extras.rs` `sort_clicks`): the sort plans the final layout first (same order as before), merges part stacks by pouring one picked-up stack over the others, then permutes with the cursor as the temporary: a cycle of k stacks costs k+1 clicks; stacks already in place are skipped, identical stacks are matched so the fewest move, and where vanilla would merge instead of swap the cycle is reordered (the shortest of 18 merge orderings that ends sorted). Same Sort Delay pacing, 40–65% fewer clicks: a messy chest 48 → 28, a full chest 114 → 42, a full player inventory 86 → 51; 400 random chests 13166 → 7062, all sorted; seven small cases match a brute-force minimum. Not done: re-planning after a server resync (the sort still stops when the inventory changes, you click or the screen closes). Tests: 11 `sort_plan` unit tests, `items/eternal_sort`, `items/eternal_items`.
- **Chat separator on server change** (`net/server_separator.rs`; hooks in `app/mod.rs` `start_connecting`, `app/core.rs` and `net/config_wire.rs`, which now reads the `minecraft:brand` payload): every join to a server other than the last one (the first of a launch and singleplayer included) adds a grey local line `──── Name (address) ────` to chat, the saved-list name if there is one, and the same line to `latest.log`. A proxy moving you to another backend (the brand changing, e.g. `Velocity (...) → Paper`) adds one too; world changes within a backend and reconnects to the same server don't. The line is a local message, never signed or reportable. Chat history now also survives a transfer (`ChatState::adopt_late_history`: the new game was built before the old one dropped). Tests: unit tests, `net/eternal_server_separator`, `net/eternal_transfer`.
- **Packet Fixer equivalent** (`net/frame.rs`, `pomme-protocol` `codec.rs`, `item.rs`, `chunk.rs`): limits that kick players on big or modded servers are raised but still bounded. Frames up to 32 MiB (vanilla 2 MiB, with a 4-byte length prefix allowed), 64 MiB inflated packets (vanilla 8 MiB), NBT depth 2048 (512), a 262144-character default string limit (32767), 8 MiB chunk sections (2 MiB). What we send keeps vanilla's limits. The client has no network read timeout or NBT size accounter to raise. Tests: `pomme-protocol` (NBT 600 deep decodes, 3000 errors), net unit tests (a 10 MiB inflate, a 3 MiB frame, an oversized size still errors).
- **Hotbar Height (as the Raised mod)** (`ui/raised.rs`, read by `hud.rs`, `chat.rs`, `spectator_menu.rs`; a slider in Video Settings beside Attack Indicator, 0–40 GUI px, default 0): lifts the hotbar and everything tied to it together: hearts, armour, food, air, mount hearts, XP/jump bar and level, held item name, action bar, offhand slot, hotbar attack indicator, the spectator bar and the chat history (the chat input stays at the bottom); touch selection follows. Autosave notice and subtitles stay put, as in vanilla. Test: `ui/hotbar_height`.
- **Book screens (as the Scholar mod)** (`ui/book_extras.rs`, `ui/book_spread.rs`, `ui/book_format.rs`, `ui/book_files.rs`, a reworked `ui/book.rs`, hooks in `app/phases/book.rs`, `ui/text_edit.rs`, `world/block/model.rs`):
  - **Two-page spread** for the book and quill, written books and lecterns (the left page is vanilla's book sprite mirrored); turns move two pages, and a lectern turn sends `100 + page` as vanilla's `change_page` link does.
  - **Selection and formatting:** shift+arrows, mouse drag, double-click a word, Ctrl+A, copy/cut/paste (copying strips `§` codes). A toolbar over the selection has bold, italic, underline, strikethrough, obfuscated, reset and the 16 colours (also Ctrl+B/I/U), written as vanilla `§` codes. The codes count toward the 1024 per page, and an edit that doesn't fit is refused with a note. The caret never rests inside a code. Pages with bold wrap a little early so bold text stays on the page.
  - **Signing screen** on the spread: a title box, "by <author>" and a live preview. The author is the server's; no custom author.
  - **Import/export:** Export (with a "Formatting: On/Off" toggle) writes `books/book-<time>.txt`; Import picks from an in-game list of those files and is undoable; imported text splits by word to fit 1024 characters, 14 lines and 100 pages. Viewers can export too.
  - **Dyed books:** a `book`, `writable_book`, `written_book` or `enchanted_book` with `dyed_color` is tinted in the hotbar, inventory and hand (the whole sprite, not only the cover).
  - **Earlier extras:** undo/redo (Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z), PageUp/PageDown, Alt+Home/End, Insert/Delete Page, click to place the caret, an `n/1024` counter; Home/End and Ctrl+F search (text or page number) in written books and lecterns.
  - Server packets are vanilla's throughout.
  - **Reading pose (`renderer/pipelines/entity_renderer/book_pose.rs`, hook in `compute_anim`): a player holding a written book or book and quill in the main hand raises it in front of the chest, only when not mid-swing and the other hand isn't using a bow, shield or similar; armor follows; skipped when a CEM (Fresh Animations) player model is shown; the local player in F5 with a book and quill open also scribbles. Book tooltip (`ui/book_tooltip.rs`, `app/phases/book_hover.rs`; Options > Controls > Books > Book Tooltip): the book's title and author near the crosshair on a lectern. Vanilla servers never send a lectern's book, so it is learned when you open the lectern and kept on that block until it loses its book. Chiseled bookshelf items aren't sent either, so an occupied slot shows "Book" (the item path stays for servers that do send them). A lectern's book takes `dyed_color` once known (`BlockEntityRenderInfo.tint`). Tests: `player/book_pose`, `ui/book_lectern_tooltip`, `ui/book_shelf_tooltip`. Not done: a singleplayer dye recipe for books.
- **CEM part files keep their order** (`renderer/optifine_entity/cem.rs`): a `.jpm` part file's animations were re-read through `serde_json::Value`, which sorts keys, so their steps ran alphabetically. Fresh Animations' villager (`villager.jem` → `root` → `villager_animations.jpm`) sets `body.ty = head.ty + …` after writing `head.ty`; sorted, the body read head's rest value and sat 24 px off. The torso vanished, the crossed arms sat back, and the clothing layers, drawn on the same posed mesh, went with it. Part files now keep file order. Test: `part_file_animations_keep_file_order`; `entities/cem_model`, `entities/etf_emissive`, `blocks/eternal_custom_anim`.
- **26.4 zombie data indices** (`net/entity_data.rs`, `entity/mod.rs` `apply_entity_data`): 26.4 zombies sync a freezing conversion flag at 19 (`DATA_FROSTBITE_CONVERSION_ID`), which pushes the zombie villager's cure flag to 20 and its villager data to 21. The client read the type and profession only up to 20, so zombie villagers drew as plains/none, and it read the cure at 19. Both now follow 26.4, and either conversion (drowning or freezing) shakes a zombie, as vanilla's `isShaking` does. Tests: `zombie_conversions_follow_the_26_4_indices`, `entities/villagers`.
- **Mouse Tweaks and More Mouse Tweaks** (`ui/mouse_tweaks.rs`; hooks in `ui/container.rs`, `app/phases/in_game.rs`, `ui/shift_sweep.rs`, `ui/item_extras.rs`, `app/input/controls.rs`, the Controls tab's "Mouse Tweaks" group): RMB drag with a carried stack puts one item into each slot entered (once per slot, including slots already holding it); LMB drag from a stack of the carried item picks up each matching stack that fits (a left press on anything else keeps vanilla's spread); Shift+LMB drag shift-clicks each slot (the existing sweep, now with an option); the wheel over a slot moves one item per notch between chest and inventory or main rows and hotbar (empty cursor; Normal, Inverted or Position-Aware direction; search order option). From More Mouse Tweaks, Alt+LMB drops a stack and an Alt drag drops each slot entered. Every gesture is ordinary vanilla clicks started by your own mouse, with no timers; locked hotbar slots are never touched. On Hypixel (whose forum reports bans for Mouse Tweaks) every tweak is off unless "Tweaks on Hypixel" is turned on. Not done: More Mouse Tweaks' Ctrl "all matching" variants (many clicks from one action), recipe-book scrolling and bulk craft or trade. Tests: 11 `mouse_tweaks` unit tests, `items/eternal_mouse_tweaks`, `items/eternal_items`, `items/eternal_sort`.
- **Friends and Open to LAN** (`ui/menu/friends_screen.rs`, `ui/menu/presence.rs`, `online.rs`, `app/online_host.rs`, `pomme-singleplayer/src/lan.rs`; hooks in `ui/pause.rs`, `app/mod.rs`, `app/phases/in_game.rs`, `app/input/mod.rs`, `ui/menu/servers.rs`): the pause menu has Friends and Open to LAN / Close to LAN. Opening serves the SteelMC world over TCP (up to 8 players) and announces it with vanilla's LAN beacon (UDP multicast 224.0.2.60:4445, `[MOTD]…[/MOTD][AD]port[/AD]`). The Friends key (`key.friends`) is unbound by default because O is the shader pack selection key. Online Options > Visibility (Hidden, Limited, Full; default Full) replaces the two old switches and decides what our presence post says (Online, Online (World), Online (Server), Online (LAN), Online (Realm)), as vanilla 26.4 does. Opening to LAN prints an invite code `EC-XXXX-XXXX-XXXX` (the host's LAN IPv4 and port plus a check byte) that Direct Connection accepts in place of an address. What 26.4 actually has: presence is only a status word POSTed to `/presence`, and the only push channel (authlib's signalling WebSocket) delivers presence and friend-list updates; `MultiplayerScope` is OFF or LAN, and the online hosting, Invite and Ask to join strings in the lang file are used by no code. So friend invites, Ask to join, an Online scope, UPnP and listing LAN worlds in Multiplayer are not built. **Guest login:** the server config stays offline (the host's own connection is the in-process pipe), but each TCP guest carries a per-connection `GuestLogin` (SteelMC patch `steel-login/src/eternal_guest.rs`, hooks marked `// Eternal:` in `handlers/login.rs`). With a signed-in host, guests get the encrypted handshake and the session server's `hasJoined` (kicked with vanilla's "unverified username" message if it refuses); with an offline host they are admitted unverified, and the opening chat line says guests are not verified. In both modes a guest whose name (case-insensitive) or UUID matches a connected player, the host included, is kicked ("name taken"); the host's UUID is the offline UUID of its name, so the same account on another PC is refused by name. `ETERNAL_SESSION_SERVER` points `hasJoined` at a mock (default Mojang's). Not done: compression for guests (SteelMC pre-encodes broadcast and chunk packets with the server's single threshold, so guests stay uncompressed). Tests: `online/open_to_lan`, `online/visibility_option`, `ui/eternal_friends`, unit tests for presence, invite codes and the beacon.
- **Voice chat, compatible with Simple Voice Chat** (crate `pomme-voice` for the protocol, Opus and the relay core; client `voice/`, `audio/voice_capture.rs`, `audio/voice_out.rs`, `net/voice_wire.rs`, Settings' Voice Chat tab `ui/menu/options/video_settings/voice_tab.rs`; host `pomme-singleplayer/src/voice_host.rs` and SteelMC `steel-core/src/eternal_voice.rs`). Speaks SVC compatibility version 20 (SVC 2.6.28 for 26.4): the `voicechat:*` plugin-channel handshake (secret request and response), then UDP to the voice server, AES-128-GCM with a 12-byte IV, with authentication, keepalive, Mic and PlayerSound packets, an end-of-speech packet and player-state messages. Written from the protocol's packet layouts, without SVC's code. Opus is `libopus_sys` with `bundled` + `static` (builds libopus with CMake on Linux and Windows; `audiopus_sys` and `opus-static-sys` install to `lib64` on Fedora and fail to link). Capture and playback go through OpenAL (capture device, sources at the speaking player for proximity, per-speaker volume, gap concealment). Push to talk (Caps Lock, as in SVC) is the default activation; voice activation with a threshold is an option. M mutes the mic, N turns voice chat off, Whisper is unbound. A HUD icon shows talking, muted or deafened, and a speaker mark is drawn over speaking players. The Voice Chat tab has activation, threshold, input and output device, mic and output volume, a level meter, a mic test (loopback), mute and deafen. On a server without SVC nothing happens. The integrated server hosts an SVC-compatible voice server on a system-chosen UDP port, relaying by distance within a dimension, so LAN guests can talk; `CRawCustomPayload` was added to SteelMC because its `CCustomPayload` length-prefixes plugin payloads. Not done: groups, per-player volume UI, output device changes before restart, the host's voice-state broadcast, and a test against a real SVC server (the harness runs one client; audio between players is covered by an integration test with three protocol clients against the relay core). Tests: `cargo test -p pomme-voice` (17), client `voice` unit tests, `voice/voice_singleplayer` (fake mic, silent).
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
- **Resource-pack items**: an item model made of several generated models
  (Hypixel SkyBlock's drills are a head and a handle, each parented to
  `item/bow`) drew nothing; the parts' layers are now stacked into one flat
  item. Elements rotated with 1.21.11's `{"x", "y", "z"}` angles load.
  Test: `items/custom_item_models`, with the `eternal_custom_items` fixture
  pack.
- **Placing swings for every block**: the client only knew an item placed
  a block when that block has a single state (stone, sand, planks), so
  logs, slabs, stairs, leaves, fences, doors, beds and the like placed
  (the server put them there) with no arm swing and no hand dip. Any item
  named as a block now swings and dips like vanilla's `BlockItem.useOn`,
  and one that would land inside you fails as vanilla's does
  (`HandItem::block_item`). The block still appears when the server says
  so; predicting each block's placed state is the TODO in
  `predict_place`. Test: `player/place_log_swing`.
- **Item names**: a held item's name over the hotbar was italic for every
  custom name, even one that turns italic off (as most servers' do). The
  italic default now gives way to the name's own style.
- **Distant terrain**: the blocks of distant terrain repeated their texture
  once per block again, not once per level-of-detail cell, so far blocks no
  longer look huge. After a resource pack reload the old meshes no longer
  draw other blocks' textures (planks and stone bricks) until rebuilt. Test:
  `world/distant_models_reset`.
- **Fishing**: Pomme dropped fishing hooks. The hook is drawn now, facing
  the camera, with its line sagging to the rod in your hand (in first
  person, to the rod on screen), and the rod switches to its cast model
  (vanilla's `fishing_rod/cast`) in hand, on other players and in the
  hotbar while its hook is out (`app/phases/fishing_hook.rs`). Test:
  `items/fishing`.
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
- **Integrated server crash**: Steel's `chat!`, `command!` and `console!`
  macros panic without a console logger, which only its standalone server
  sets up, so the first chat message or logged command in singleplayer
  took the server down. Their lines now go
  to the client's log (`ClientLogLogger` in `pomme-singleplayer`). Test:
  `world/singleplayer_chat`.
- **Memory** (2026-12-13): a light section of one level keeps the level
  alone, not 2 KiB of it; the title panorama's textures are freed in game
  and rebuilt on return; GPU memory blocks start at 32 MB (16 MB for host
  memory) and grow to 256/64 MB instead of starting large. At render
  distance 8, RAM fell from 402 to 353 MB, VRAM from 554 to 527 MB and
  host-visible GPU memory from 67 to 18 MB. `ETERNAL_GPU_REPORT=<file>`
  writes the allocator's report; test `perf/memory`.

- **Frame pacing** (`app/frame_pacing.rs`): menus outside a world run at
  the monitor's refresh rate instead of vanilla's 60. With VSync on, a Max
  Framerate at, above or within 20% under the refresh rate (the default 120
  on a 144 Hz monitor) is left to VSync, which paces frames evenly; a cap
  just under the refresh rate shows frames for one refresh or two by turns.
  A lower cap, chosen to save power, still applies.
- **Pipeline cache**: GPU pipelines are made through a Vulkan pipeline cache
  saved to `cache/<version>/vulkan_pipelines.bin` and read back on the next
  start when it is the same GPU and driver
  (`renderer/rhi/vulkan/pipeline_cache.rs`), so drivers without a shader
  cache of their own don't compile every shader at each launch.
- **Packet inflation** reuses one zlib inflater per thread instead of a new
  one (and its 32 KiB window) per packet: 6% faster on a chunk-sized packet
  (`net/frame.rs`, timing test `inflate_speed`). The build already uses
  flate2's zlib-rs backend.
- **UI animations** (`ui/anim.rs`): button highlights fade in (80 ms) and
  out (160 ms); the mouse wheel glides the server, world, friends and
  options lists over about 120 ms instead of jumping; and a menu screen
  fades in over 130 ms as it opens, its backdrop excepted so going between
  menus doesn't flicker. Inventories and other containers still open at
  once.

Screenshots and inventory:

- **4K screenshots**: F2 draws the next frame once at 3840 × 2160 off
  screen (the HUD scaled to match), whatever the window's size, then the
  window carries on at its own size (`Swapchain::begin_offscreen`,
  `Renderer::request_screenshot`). A window already 4K or larger is shot as
  it is. The PNG is written with the best lossless compression and adaptive
  filtering, and F2 copies the image to the clipboard too
  (`renderer/screenshot.rs`, through `arboard`). Test: `ui/screenshot_4k`.
- **Shift-drag**: in any container screen, shift-click a slot and keep the
  button down: every other filled slot the cursor passes over is
  quick-moved too, once each (`ui/shift_sweep.rs`). Letting go of shift
  pauses it; letting go of the button ends it. Test:
  `player/shift_drag_inventory`.
- **Leaf Culling** (Video Settings > Performance, on by default):
  a leaf face looking into the canopy is skipped once three leaves lie in
  front of it, the depth mode of the More Culling mod. The outer layers
  draw exactly as vanilla's do, gaps and all, so trees look the same from
  outside; only faces buried behind them go. In a dense oak canopy that is
  48% fewer leaf quads and 42% fewer quads in all. Test:
  `blocks/leaf_culling` (shots `off` and `on`).

Not supported yet: gradients (drawn as their first colour), SVG and decoded
images, and path drawing. Blurred shadows are drawn as three layers.

## Open work

- **FPS has been getting worse** (user report, 2026-12-14). Measure before
  changing anything: run the same `perf/*` in-game scenes and `--chunk-bench`
  on recent commits and an older baseline, and bisect any drop. Suspects from
  recent work: the row-by-row depth copy for shader packs
  (`copy_depth_flipped`, every shader frame), the custom-model settle passes,
  and the late text, item and crack passes over a shader pack.

## Protocol engine: 26.4 native (2026-12-16)

The client now speaks 26.4 natively: registries, packet tables, block
states, item grammar and item defaults are 26.4's. Every older version
(26.3 down to 1.20.1) is rewritten into 26.3's layouts by the existing
per-version rewrites, then lifted to 26.4 by `v777.rs`:
- spawn info loses the seed and `isDebug`; chunks get one biome per cell;
- `explode` drops its knockback (sent ahead as `add_entity_motion`) and makes
  its particle and sound optional;
- stepped entity moves get `startImmediately`, position sync gets a head yaw;
- `transfer` gains a properties map; two particles gain a float;
- serverbound `player_action` loses 26.4's `CANCEL_USE_ITEM` slot;
- command trees: `brigadier:*` parsers are renamed and given 26.4's
  properties, and suggestion providers become 26.4's ids.

Singleplayer (SteelMC, which speaks 26.3) is a translated 26.3 session.
Item components that changed in 26.4: `tooltip_display` has `split_lines`,
`equippable` and `consumable` sounds are optional with no default, and
`dispense_behavior` is new (read and kept; its click hash isn't matched yet,
so a stack carrying it in its patch is resynced). Item defaults are
regenerated with `just _oracle reference/26.4/server.jar DefaultComponents
pomme-item/src/data/default-components.json`. Server particle kinds are
looked up by name, not 26.3 ids. Tests that set the process-wide session
protocol hold `version::session_test_lock()`.

## Layout

| Path | What it is |
| --- | --- |
| `eternal-launcher/` | The GPUI launcher. It is a Cargo workspace of its own, because GPUI's freetype clashes with the client's. |
| `eternal-net/src/translate/v777.rs` | The last step of every translation: 26.3's layouts lifted to native 26.4's. |
| `pomme-client/src/net/session_keys.rs` | 26.4's login key exchange. |
| `eternal-plugin-api/` | The crate plugins build against: the C ABI and the safe `Plugin` trait. |
| `pomme-client/src/plugins.rs` | The plugin loader, and the game's side of the ABI. |
| `plugins/example-hud/` | The example plugin. |
| `eternal-ui/` | GPUI embedded in the game: the platform, the Minecraft-font text system, and the scene-to-draw-commands converter. |
| `pomme-client/src/ui/menu/eternal/` | The GPUI page engine (unused since Plugins joined Settings). |
| `pomme-client/src/ui/eternal_debug.rs` | The F3 screen's cards. |
| `packaging/eternal/` | The desktop entry and icon. |

The launcher's background painting is in
`eternal-launcher/assets/background.jpg`. Body text uses Open Sans Medium, the
logo, main button and headings use Montserrat SemiBold, and the game log uses
JetBrains Mono Regular and Bold. All three are under the SIL Open Font License
(`eternal-launcher/assets/fonts/OpenSans-OFL.txt`,
`eternal-launcher/assets/fonts/Montserrat-OFL.txt`,
`eternal-launcher/assets/fonts/JetBrainsMono-OFL.txt`). The settings button's
gear is Lucide's `settings` icon (ISC License), as
`eternal-launcher/assets/icons/gear.svg`. All four are listed in
`THIRD_PARTY_LICENSES.md`.

## Shader packs: cutout terrain alpha test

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

## Built-in shader removed (2026-12-15)

Eternal Classic and Eternal Vivid, the clean-room native shader, are gone at
the user's request: the client draws either vanilla or a real shader pack
(Modrinth packs in `shaderpacks/`). Removed: `renderer/native_shader/`,
`renderer/shaders/native/`, its option rows and `native_shader` settings, its
harness options, distant terrain's unlit path, and its test scripts. A saved
`shader_pack` of either old name loads as off. Its history is in git
(last commit with it: a254eb4f) and `docs/eternal/PERF_DECISIONS.md`.

## Shader packs: custom images, compute programs and `at_midBlock` (2026-12-15)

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
- **Late geometry with a pack:** the block outline, chunk
  borders, hitboxes and the world border draw over the pack's final image
  against its depth, as items and name tags already did (before
  2026-12-16 the outline and the weather weren't drawn at all with a pack).
  Packs whose `shaders.properties` doesn't say `clouds=off` also get
  vanilla's clouds there, as with Iris.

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

## GPU profile: small BAR, Reflex, Anti-Lag

`renderer/rhi/vulkan/gpu_profile.rs` reads the GPU at startup (vendor,
discrete or integrated, CPU-visible VRAM, a transfer-only queue, the
low-latency extensions) and logs one line, also in F3's GPU card. On a
small BAR window (256 MB, no Resizable BAR) uploads of 4 MB and up go to
system memory (`Allocator::set_large_host_outside_bar` in
`pomme-gpu-allocator`). NVIDIA Reflex (`VK_NV_low_latency2`) or AMD
Anti-Lag (`VK_AMD_anti_lag`) pace frames when the driver offers them.
`ETERNAL_GPU_PROFILE=generic`, `ETERNAL_LOW_LATENCY=0` and
`ETERNAL_FORCE_SMALL_BAR=1` override. See PERF_DECISIONS, audit 8.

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

## Server resource packs: vanilla's download headers

Pack downloads send vanilla's `User-Agent: Minecraft Java/<version>` and
`X-Minecraft-Username`, `-UUID`, `-Version`, `-Version-ID` and
`-Pack-Format` (`PackHeaders` in `resources/packs/download.rs`). Without
them Wynncraft's pack host answered 403 Forbidden.

## Shader packs: switching without remeshing (2026-12-15)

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

## Shader packs: Iris's buffer sizes, scales, mipmaps and shadow distances (2026-12-15)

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

### Item models: composing large combinations on demand (2026-12-15)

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

Paths in older sections that name `src/shaderpack/...` now mean
`eternal-shaderpack/src/...`.

### Crate split: the UI and network layer (2026-12-15)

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
- **`rendertype_lines`** is not run: its one effect in MineTanki, no outline
  for the block the camera is inside, is done natively when a pack overrides
  that program.

Not covered: held items (the hand pass) still draw with our shader, as does
everything vanilla draws with other core programs (terrain, entities,
particles). Tests: `packs/eternal_core_text_minetanki` and
`packs/eternal_core_item_minetanki`, with the server's pack as the git-ignored
fixture `MineTanki_test.zip`. What MineTanki does with them only shows on its
server.

## Singleplayer servers (2026-12-15)

A world now runs on a server picked per world instead of always SteelMC:
**Fabric** (the default for new worlds), **Paper**, **Pumpkin** or
**SteelMC**, in any game version from 26.3 up the server offers. Nothing is
bundled: the server and the Java it needs are downloaded on first use into
`<game dir>/local-servers` and shared by every world.

- **Crate `eternal-localserver`:** the version catalogs (Fabric's meta, Paper's
  downloads API, Pumpkin's releases), Adoptium Java (the major the game
  version needs), the per-world `eternal-server.json` (server, version, Java
  arguments, add-ons; a world without one is an old SteelMC world), the
  server process (`ServerProcess`: free local port, `server.properties` /
  `eula.txt` / `ops.json` written from the world's settings, ready when its
  port accepts a connection, stopped with `stop` then killed after a grace),
  and Modrinth add-ons (`addons.rs`: server-side mods for Fabric,
  `server_side` required/optional and `client_side` optional/unsupported;
  plugins for Paper).
- **spark preinstalled** (2026-12-16): a Fabric world's first start puts in
  spark (the profiler, `/spark`) and the Fabric API it needs from Modrinth
  (`addons::install_defaults`). It's recorded in `eternal-server.json`
  (`defaults_installed`) once both went in, so one the player removes later
  stays removed; a failed one (offline) is tried again at the next start.
  Paper bundles its own spark, and Pumpkin and SteelMC run no Java mods.
  Until this date no server mod or plugin installed at all: the Modrinth
  downloader (`eternal_modrinth::install`) took only `.zip` names, written
  for resource packs; add-ons now download with `download_with(.., ".jar")`,
  and a stored add-on's file is deleted only if its name is a plain `.jar`.
- **Where files live:** the server runs in `<world>/.server/`; the world stays
  in the save folder (Fabric `--universe`/`--world`, Paper
  `--world-container`/`--level-name`), so the world list, backups and
  Distant Terrain see it as before.
- **Client:** `Transport::Local` resolves to `127.0.0.1:<port>` once the
  server is up; the connecting screen shows the download and start-up
  progress; leaving the world stops the server (also when it is still
  starting). Open to LAN is not offered on these worlds yet.
- **UI:** Create World has a **Server** tab (server, version, Java
  arguments, Mods/Plugins, Edit Configs); Edit World has **Server
  Settings...**. The add-on screen searches Modrinth with Add/Remove per
  result; the config editor opens `server.properties`, the Bukkit/Spigot/
  Paper files and `config/**` text files.
- **Tests:** unit tests in the crate; `cargo test -p eternal-localserver
  --test live -- --ignored` downloads and starts real Fabric and Paper
  servers (about 7 s each once cached); in-game `world/singleplayer_fabric`.
