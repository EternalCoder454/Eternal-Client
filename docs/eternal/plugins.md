# Plugins

Client plugins (native Rust libraries and sandboxed WebAssembly), the UI
edits plugins can make to every surface, and per-world server plugins for
SteelMC worlds. Crates: `eternal-plugin-api`, `eternal-wasm`,
`eternal-wasm-sdk`, `eternal-server-plugin-api`. Zoom used to be a plugin and
is now built in: see [gameplay.md](gameplay.md#zoom).

## Native plugins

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

## Writing a native plugin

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

[`plugins/example-hud`](../../plugins/example-hud/src/lib.rs) is a complete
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

## WebAssembly plugins and UI edits (2026-12-16)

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
