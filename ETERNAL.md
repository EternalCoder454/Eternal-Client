# Eternal Client

Eternal Client is a Minecraft Java 26.4 client written in Rust on Vulkan,
with its own launcher. It started as a fork of
[Pomme](https://github.com/PommeMC/Client) (GPL-3.0-or-later) and has been
its own project since 2026-12-15. The goal is a clean, vanilla-faithful,
fast client for Linux and Windows, not a PvP client: it joins 26.4 servers
(and older ones through version translation), runs singleplayer worlds on a
downloaded local server, draws real OptiFine/Iris shader packs and
resource packs' OptiFine-format features with its own code, and takes
native and WebAssembly plugins.

This file is the index. Each topic doc below says how that part of the
client works now; history and removed systems are in the changelog.

## Topic docs

| Doc | What it covers |
| --- | --- |
| [launcher.md](docs/eternal/launcher.md) | Installing on Linux (`scripts/install.sh`), the Windows MSI, the launcher's Play/Install/Update button, sign-in, game log view, look and fonts. |
| [ui.md](docs/eternal/ui.md) | Menus and theme, Settings (sidebar, search, profiles, vanilla import), Key Binds, server list search and pins, HUD and F3 cards, chat extras and mentions, tooltips, advancements and statistics, container and book screens, embedded GPUI. |
| [gameplay.md](docs/eternal/gameplay.md) | Zoom, Always Sprint and Inventory Movement, movement parity with vanilla, the third-person camera, placing blocks (hand dip, swing, prediction, sounds), inventory sorting and Mouse Tweaks, combat feedback, fishing. |
| [rendering.md](docs/eternal/rendering.md) | The GPU layer and frame, video options and frame pacing, terrain meshing and quad records, culling (faces, entities, leaves, More Culling), dynamic lights, batched block entities, particles, distant terrain. |
| [shaderpacks.md](docs/eternal/shaderpacks.md) | OptiFine/Iris shader packs: settings screen, switching without remeshing, alpha test, custom images, compute programs, storage buffers, LabPBR, Iris buffer sizes and scales, geometry drawn through the pack, shadows, distant terrain through `dh_terrain`. |
| [entities.md](docs/eternal/entities.md) | Entity rigs as data (`eternal-models/rigs/*.jpm`, keyframe JSON), ETF/EMF/CEM features and Fresh Animations, mannequins, entity data, crowd and hologram performance. |
| [items.md](docs/eternal/items.md) | How items draw (chests, special models, glint, heads), maps and item frames, resource-pack item models, custom item textures, on-demand composite models. |
| [resources.md](docs/eternal/resources.md) | Resource pack folders, remembered and async-reloaded packs, server pack downloads and repaired zips, the Modrinth browser, connected textures, Better Grass, custom animations, TTF fonts, resource packs' core shaders. |
| [protocol.md](docs/eternal/protocol.md) | The native 26.4 protocol and the `v777.rs` lift from older versions, faster joins, transfers and cookies, per-server versions, the net thread, packet limits, packets the client now handles. |
| [singleplayer.md](docs/eternal/singleplayer.md) | Local servers per world (Fabric, Paper, Pumpkin, SteelMC; `eternal-localserver`), Modrinth add-ons, Java downloads, and the in-process SteelMC path with its patches. |
| [online.md](docs/eternal/online.md) | The Friends screen, Open to LAN and guest login, Simple Voice Chat compatible voice, Discord Rich Presence, Eternal Friends world sharing and chat, opt-in telemetry. |
| [plugins.md](docs/eternal/plugins.md) | Native client plugins (C ABI), writing one, WebAssembly plugins and their UI edits, per-world server plugins. |
| [performance.md](docs/eternal/performance.md) | CPU and memory work across the client, audits, and the benchmark scenes that measure it. |
| [crates.md](docs/eternal/crates.md) | The path layout table and the 2026-12-15 crate split, crate by crate. |
| [development.md](docs/eternal/development.md) | The Linux-and-Windows rule, build speed and PGO, test-runner details, open work. |
| [changelog.md](docs/eternal/changelog.md) | History: removed or replaced systems (the built-in Eternal Classic/Vivid shader, the Eternal GPUI theme, SteelMC as the only singleplayer server), superseded steps, and ideas measured and dropped. |

Paths in the topic docs were mostly written before the crate split; each
moved module is re-exported at its old path. See
[crates.md](docs/eternal/crates.md) for where things went.

## Other docs

- [AGENTS.md](AGENTS.md): how to work on this code, where each crate sits,
  the fast build-and-test loop and the rules.
- [docs/eternal/HANDOFF.md](docs/eternal/HANDOFF.md): where work stands and
  what's next.
- [docs/eternal/PERF_DECISIONS.md](docs/eternal/PERF_DECISIONS.md):
  performance ideas that were measured and not kept (and why, with the
  numbers and the code of each attempt).
- [BUILDING.md](BUILDING.md): build dependencies and building, Windows
  included.
- [tests/ingame/README.md](tests/ingame/README.md): the in-game test harness
  and its scripts.
