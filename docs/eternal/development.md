# Development: platforms, builds and test tooling

Building is in [BUILDING.md](../../BUILDING.md) and the in-game tests in
[tests/ingame/README.md](../../tests/ingame/README.md); this file has the
platform rule, build-speed and PGO notes, test-runner details and open work.

## Platforms

Eternal Client targets Linux and Windows alike. Platform-specific work (thread priority,
timers, file I/O) comes with the other platform's equivalent or a `cfg`
fallback, and performance work should help both.

## Build speed and PGO

- **Build speed** (2026-12-14; `pomme-client/build.rs`, `.cargo/config.toml`, `[profile.perf]` in `Cargo.toml`): the build script tracks every shader include from the folder listing (`dyn_light.glsl` was missing, so editing it alone rebuilt no shader), compiles the 88 shaders on up to 8 threads and re-deflates block data only when its JSON is newer. The parallel compiler frontend is on (`-Z threads=8`, nightly): pomme-client from scratch 44.2 to 37.0 s with 8 jobs, an edit-rebuild 4.8 to 4.6 s, lowest free memory 21.8 to 21.5 GB. `[profile.perf]` (release with 16 codegen units and line tables) is for benchmark builds only; compare a perf build only with another perf build. The installed release keeps `codegen-units = 1`, measured 3-20% faster in benches. Tried and dropped: `split-debuginfo = "unpacked"` for dev (edit-rebuild 4.4-4.6 s either way). For renderer, UI or multiplayer work, `cargo check -p pomme-client --no-default-features --features test-harness` leaves out the integrated SteelMC server (singleplayer); a recheck after an edit takes about 2 s.

- **Build tuning and PGO** (`scripts/install.sh`, `scripts/pgo.sh`, `just pgo`, `[profile.pgo]` in `Cargo.toml`, `llvm-tools` in `rust-toolchain.toml`, `INGAME_TEST_CLIENT` in `tools/ingame-test`): `ETERNAL_NATIVE=1 ./scripts/install.sh` builds with `-C target-cpu=native` in `target/native`; it's off by default because measured it gave no frame-rate gain and meshed glass ~20% slower. `just pgo` builds an instrumented client, trains it headless on `perf/uncapped`, `perf/eternal_lobby_heavy`, `perf/pgo_worldgen` and `--cpu-bench mesh`, and rebuilds with the profile and fat LTO into `target/pgo` (~25–30 minutes; `PGO_SKIP_TRAIN=1` reuses the profile). PGO meshed 15–20% faster (foliage 1.19 → 0.98 ms, plains 574 → 475 µs); frame rates in the GPU-bound perf scenes showed no clear change, so the install doesn't use it. Flags go through `CARGO_ENCODED_RUSTFLAGS` because the repo path has a space. `INGAME_TEST_CLIENT=<bin>` runs the harness against another client binary.

## Test runner

- **Test lanes** (`tools/ingame-test/src/main.rs`): `INGAME_LANE=<name>` gives a harness run its own worker folders (`target/ingame/workers-<name>/`), so a perf run and a quick run can go at the same time.

- **ingame-test: clean saves per script** (`tools/ingame-test/src/main.rs` `run_script`): the worker's `saves` folder is emptied before every script, so a world left by an earlier script (cheats off, a newer `last_played`) can't sort ahead of the `fresh` fixture and turn its commands into "Unknown command". Particle scripts must also set `deterministic = false`: the default hold clears and skips particles.

## Several clients and AI agents (2026-12-16)

Launch flags (`pomme-client/src/args.rs`), in every build:

- `--instance <name>`: a second window on the same folder. It logs to
  `logs/latest-<name>.log`, never writes settings files (options, server
  list, profiles, per-server settings, chat history, locked slots:
  `disk_writer::set_read_only`), stays out of Discord, and shows the name in
  the window title.
- Without `--instance`, the first game in a folder holds
  `logs/latest.log.lock` and owns `latest.log`; another one started there
  logs to `latest-<pid>.log` instead of rotating away a log still being
  written, and leaves Discord to the first.
- `--profile <name>`: plays from `profiles/<name>` (its own settings,
  worlds and packs; assets and caches stay shared).
- `--server <address>`: joins at launch (`--quick-access-multiplayer`).
- `--mute`: every sound silent this run; saved volumes untouched.
- `--no-discord`, `--window-title <title>`, `--window-pos X,Y` (Wayland
  ignores positions: only the compositor places windows there).
- The pipeline cache now writes through a temporary file per process, so
  two games closing together can't mix one file.

Test-harness builds (`--features test-harness`) are what agents drive:

- `--harness-port 0` and the discovery file (above). Each connection gets
  its own thread.
- Commands for agents (`harness/agent.rs`): `buttons` (every button on
  screen, label and rect: the screen as a list instead of pixels),
  `click_button {label}`, `window_state` (phase, screen name, focus, size,
  GUI scale, server, instance), `target` (the crosshair's block with its
  state, or entity with distance), `screenshot` with `max_width`, and
  `subscribe {events}`, which turns a connection into a stream of `phase`,
  `screen`, `chat`, `health` and `death` events (compared once a frame,
  free until someone subscribes).
- `tools/eternal-mcp`: an MCP server (stdio) for Claude, Gemini or local
  models. Tools: `list_instances`, `spawn_client`, `stop_client`, `state`,
  `ui`, `click`, `type_text`, `chat`, `screenshot` (an image), `events`
  (what happened within a wait) and `command` (any harness command). It
  starts `ETERNAL_CLIENT_BIN`, else the `pomme-client` beside it, with
  `--harness-port 0 --instance <name> --mute`. Build both with
  `cargo build -p pomme-client --features test-harness -p eternal-mcp` and
  register `target/debug/eternal-mcp` as a stdio MCP server.

Checked live (headless, 2026-12-16): spawn, state, buttons, clicking
Settings (the stream reported the new screen), a 400 px screenshot, an
unknown button's error, stop and the discovery file's cleanup; an
`--instance` wrote no settings file. Not checked live: `target` and the
chat, health and death events in a world.

## Open work

- **FPS has been getting worse** (user report, 2026-12-14). Measure before
  changing anything: run the same `perf/*` in-game scenes and `--chunk-bench`
  on recent commits and an older baseline, and bisect any drop. Suspects from
  recent work: the row-by-row depth copy for shader packs
  (`copy_depth_flipped`, every shader frame), the custom-model settle passes,
  and the late text, item and crack passes over a shader pack.
