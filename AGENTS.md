# Working on Eternal Client

A guide for anyone changing this code, people and AI tools alike. Read it
before your first change; it's short on purpose and points to the long docs.

Eternal Client is a Minecraft Java 26.4 client in Rust on Vulkan. It started
as a fork of Pomme and has been its own project since 2026-12-15. Goal: a
clean, vanilla-faithful, fast client (not a PvP client).

- **What each feature does and why:** [ETERNAL.md](ETERNAL.md), an index of
  topic docs in `docs/eternal/` (rendering, shader packs, entities, UI,
  singleplayer, protocol...); history is in
  [docs/eternal/changelog.md](docs/eternal/changelog.md).
- **Where work stands, what's next:** [docs/eternal/HANDOFF.md](docs/eternal/HANDOFF.md).
- **Ideas measured and dropped:** [docs/eternal/PERF_DECISIONS.md](docs/eternal/PERF_DECISIONS.md).
- **Building, including Windows:** [BUILDING.md](BUILDING.md).
- **In-game tests:** [tests/ingame/README.md](tests/ingame/README.md).

## Where things live

Lower crates never depend on higher ones. Change the lowest crate that owns
the thing, so less recompiles.

| Layer | Crate | Owns |
|---|---|---|
| App | `pomme-client` | `main`, the main loop and its phases (`app/`), the test harness (`harness/`), CPU benchmarks |
| UI | `eternal-client-core` | menus and Settings (`ui/menu/`, on/off settings in `ui/menu/options/toggles.rs`), HUD, chat, containers, friends, plugins, singleplayer and local server control |
| Network and input | `eternal-net-client` | the server connection and packet handling (`net/`), voice chat (`voice/`) |
| | `eternal-input` | key bindings and actions, mouse, gamepad, touch, zoom, the key names text shows |
| Services | `eternal-client-services` | accounts, self-update, data folders, Discord presence, logging and crash reports, the background file writer |
| Rendering | `eternal-render` | the frame (`renderer/mod.rs`), every pipeline (`renderer/pipelines/`): entities, items, particles, sky, shader packs |
| | `eternal-terrain` | chunk meshing, terrain drawing, distant terrain (`distant/`) |
| | `eternal-shaderpack` | OptiFine/Iris pack parsing, GLSL preludes per geometry, program fallbacks |
| | `eternal-rhi`, `pomme-gpu-allocator` | the Vulkan layer and its memory |
| | `eternal-gui` | the retained UI node tree (plugins can edit every surface) |
| Game | `eternal-game` | entities, the local player, physics, interaction, inventory clicks, options data |
| | `eternal-models` | vanilla entity and block-entity models; poses as data in `rigs/*.jpm` run by `rig.rs` |
| | `eternal-bake` | block and item model baking |
| | `eternal-world` | block states, chunks, light |
| | `eternal-net` | protocol code that needs no client state |
| Data | `eternal-text` | components, fonts, language files, right-to-left text |
| | `eternal-resources`, `eternal-image`, `eternal-audio` | resource packs, image decoding, sound |
| | `pomme-protocol`, `pomme-registry`, `pomme-block`, `pomme-item`, `pomme-text` | generated 26.4 protocol and registry data, item stacks, text components |
| Singleplayer | `eternal-localserver` | Fabric/Paper/Pumpkin/Steel servers in their own process, Modrinth add-ons, Java downloads |
| | `pomme-singleplayer`, `third_party/SteelMC` | SteelMC in-process (no new work planned on it) |
| Plugins | `eternal-plugin-api`, `eternal-wasm`, `eternal-wasm-sdk`, `eternal-server-plugin-api` | native and WebAssembly plugin APIs |
| Other | `eternal-launcher`, `eternal-http`, `eternal-modrinth`, `eternal-friends-proto`, `pomme-auth`, `pomme-dirs`, `pomme-install`, `pomme-voice` | launcher, HTTP, Modrinth browser, Eternal Friends' wire types (its server is the separate `eternal-services` repository), sign-in, data folders, asset install, voice protocol |

Generators: `tools/rig-gen/` (entity rig files), `tools/model-gen/` (entity
models and keyframe animations read from the game's bytecode),
`tools/protogen`, `tools/typegen`, `tools/blockgen` (protocol and registry
tables).

## The fast loop

Compiling is quick; long in-game test batches are what cost time.

1. `cargo check -p <crate>`: seconds. Checking `pomme-client` covers every crate.
2. `cargo test -p <crate>`: the unit tests of what you touched.
3. In-game: run only the scripts that cover your change, in the background:
   `just ingame-test player/armor_equip world/join` (a folder name runs the
   folder). A refactor needs at most about five; a full run is only for
   changes that alter behaviour across the game. Six at once (the default) is
   the most a desktop handles; more makes joins time out.

Always run the client headless for tests (the harness does) and with sound
off.

## Writing in-game tests

Scripts are TOML in `tests/ingame/<area>/`. Never wait a guessed time:

- After joining or a command, use `expect = { synced = true }`: a server round
  trip, terrain meshed, operator rights given, and on the first check the
  player has landed.
- After a resource pack change, use `expect = { resources = "ready" }`.
- Keep `wait_ms` only for things that take game time on purpose (a mob dying,
  an animation), with a comment saying so.

## Rules

- **Vanilla first.** Match vanilla's behaviour and name the vanilla class or
  method in a comment (`/// Vanilla \`ElytraModel.setupAnim\``). Anything
  Eternal adds on top starts its comment with `Eternal:`.
- **Clean room.** Don't copy code from Sodium, Iris, OptiFine, Distant
  Horizons, EMF or other mods; write from their public formats and docs.
- **No Mojang assets or third-party packs in the repository.** Tests read them
  from the installed game.
- **Both Linux and Windows.** Platform code goes behind `cfg` with a working
  fallback.
- **Measure speed claims.** Keep a change only if a benchmark shows it helps;
  record the dropped ones in `PERF_DECISIONS.md`.
- **Comments say why**, not what the next line does.
- **Commits:** one feature each, `cargo fmt -p <crate>` first.
