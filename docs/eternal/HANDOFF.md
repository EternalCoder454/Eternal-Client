# Eternal Client: handoff (2026-12-15)

For whoever continues this work (a person, or another AI agent). Read this,
then `ETERNAL.md` (what the client does and why) and
`docs/eternal/PERF_DECISIONS.md` (what was measured, kept and dropped).

## The project in one paragraph

Eternal Client is a Minecraft Java 26.4 client written in Rust with a Vulkan
renderer, started from PommeMC/Client and now its own project (Pomme's code
is reference only; keep its GPL notices; our license is GPL-3.0-or-later).
Singleplayer runs an embedded SteelMC server. Goals: vanilla-faithful, fast
(Linux and Windows), not a PvP client. Shader packs are real Iris/OptiFine
packs from Modrinth (the built-in shader was removed on 2026-12-15). Branch
`eternal-client`, commits are local only (never pushed).

## Rules the owner set (keep them)

- Clean room: never copy code from Sodium, Iris, OptiFine, EMF/ETF,
  Continuity, shader packs or other mods. Study behaviour and docs, write our
  own.
- Test runs are headless (cage, or gamescope for 4K) and muted
  (`ALSOFT_DRIVERS=null`); never open a window on the owner's desktop.
- Never use the owner's real Minecraft account; tests use "Tester".
- Commit locally by feature, by explicit paths; never push. `cargo fmt`
  reformats unrelated files: restore those before committing.
- Ideas that were measured and dropped go in `PERF_DECISIONS.md`, with the
  code in `docs/eternal/reverted/*.diff`.
- Machine limits: 31 GB RAM, one heavy build at a time,
  `CARGO_BUILD_JOBS=8`, no builds in `/tmp` (it is RAM).

## How to build, test and measure

Helper scripts live in `~/.cache/eternal-dev/helpers/` (outside the repo):

- `runit.sh <script ...>` runs in-game test scripts from `tests/ingame/`
  (without `.toml`) headless and prints PASS/FAIL. Logs and screenshots:
  `target/ingame/26.4/<script>/`.
- `perfbench.sh build` builds `[profile.perf]` into
  `~/.cache/eternal-dev/pomme-client-head`; copy it to `pomme-client-base`
  before a change to compare. `perfbench.sh run base|head <tag> <scripts>`
  writes `~/.cache/eternal-dev/perf-results/<tag>/`. Prefix
  `RES=3840x2160` for 4K (headless gamescope) and `ETERNAL_PACK_STAMPS=1`
  for per-pass GPU times.
  - The build compiles the work tree: don't edit source while it builds.
  - Don't compile anything while runs go; it skews CPU numbers.
  - The desktop shares the GPU, so compare GPU ms per pass, not fps.
- `stage.sh <commit>` builds a release and stages it for the launcher's
  Update button. Never stage after a failed build.
- `winbuild.sh <commit>` makes the Windows zip (zig + cargo-zigbuild).
- Unit tests: `cargo test -p pomme-client --no-default-features --features
  test-harness --lib`.
- Shader pack fixtures are the owner's zips in
  `~/.local/share/eternal-client/profiles/default/shaderpacks/`
  (Complementary Reimagined r5.10.1, Solas V3.9, Ethereal 1.0.2), git-ignored
  copies under `tests/ingame/fixtures/shaderpacks/`. Never commit them.

## Where things stand

Shader pack speed at 4K, Complementary, `perf/user_settings_pack` (owner's
settings, RX 7900 XTX): about 176 fps / 5.47 ms GPU at the start of
2026-12-15, about 195 fps / 5.03 ms after audit 10 (sky after terrain,
cutout depth pre-pass, extruded shadow frustum, narrow formats; see
`PERF_DECISIONS.md`). The owner sees 240-250 fps with Iris on Fabric, so the
target is about 4.2 ms.

Remaining GPU cost per frame (ms): terrain 1.45, Composite #1 0.61,
shadow terrain 0.65, deferred 0.46, composites #4/#5 0.37 each, sky 0.20,
water 0.24-0.55, hand 0.13. Composite and deferred are the pack's own maths.

Done on 2026-12-15 (see `ETERNAL.md` sections of that date):
- one 20-byte terrain vertex for vanilla and packs; pack toggle without
  remeshing (`terrain = "kept"` test check);
- early depth test for solid pack terrain;
- Ethereal loads (naga prototype fix);
- 8-bit signed pack buffers, `size.buffer`, `scale.<program>`,
  `MipmapEnabled` mips, `IRIS_FEATURE_BLOCK_EMISSION_ATTRIBUTE` with
  `at_midBlock.w`, `shadowDistanceRenderMul` / `entityShadowDistanceMul`;
- shadow culling by the camera frustum's planes that face the light
  (see the last section of `PERF_DECISIONS.md` audit 9 for its numbers);
- pack SPIR-V and source text freed once pipelines exist (~7 MB for
  Complementary);
- settings apply while the options screen is open; Zoom is built in;
- pack storage images (`image.*`), compute programs (`*.csh`: setup, begin,
  shadowcomp, per-stage), storage buffers (`bufferObject.*`), exact
  `at_midBlock.xyz`, `shadow.culling`, `IRIS_FEATURE_FADE_VARIABLE`,
  integer colortex formats, flat `normals` / black `specular` (ETERNAL.md
  "Shader packs: custom images, compute programs and `at_midBlock`");
- singleplayer on a downloaded server: Fabric (default), Paper, Pumpkin or
  SteelMC, per world, with Modrinth server mods, Java args, Adoptium Java
  and in-game config editing (ETERNAL.md "Singleplayer servers").

Measured and dropped (details in `PERF_DECISIONS.md`): optimizing SPIR-V
compiler (glslang + spirv-opt), near-to-far terrain order, pack atlas
without anisotropic filtering.

## Crate split (done to ~90%, 2026-12-15)

`pomme-client` (~350k lines, one crate) is now split into 17 crates; what stays in
`pomme-client` (~34k lines) is the app itself: the main loop and its phases
(`app/`), the test harness, the CPU benchmarks, launch arguments and startup.
Each moved module is re-exported at its old path, so old paths still work.
The crates, bottom to top: `eternal-core`, `eternal-image`, `eternal-http`,
`eternal-rhi` (Vulkan), `eternal-resources`, `eternal-audio`,
`eternal-modrinth`, `eternal-shaderpack`, `eternal-world`, `eternal-net`,
`eternal-models`, `eternal-bake`, `eternal-terrain`, `eternal-text`,
`eternal-game` (entities, physics, player, world state), `eternal-render`,
`eternal-client-core` (UI, network layer, voice, zoom, plugins, accounts,
updates). Details per crate are in `ETERNAL.md`, "Crate split".

The recipe that worked: `git mv` the folder into `<crate>/src`; `pub(crate)`
-> `pub`; in the client replace `mod x;` with `use eternal_x::x;`; the new
crate's `lib.rs` re-exports its sibling crates under the old `crate::` names;
test helpers go behind a `test-util` feature; harness code behind
`test-harness`; `build.rs` cfgs and `include_bytes!` paths need their own copy.
Where a module needed the whole app, the app-level function moved into the
client, or the module reads the app through a small trait (`LookInput`,
`InputQuery`, `KeyNames`). Check with
`cargo check -p pomme-client --features test-harness --tests` (seconds), the
unit tests (1795 across the crates) and ~5 in-game smoke tests.

Splitting `app/` further isn't planned: it is the program.

## What to do next, in order

1. **Pack speed, toward Iris's ~4.2 ms.**
   - Remove `copy_depth_flipped` (a full 4K depth copy) by drawing items,
     name tags and block cracks through the pack's own `gbuffers_*`.
   - Composite #1 (0.61 ms) and deferred: profile with RGP/RADV to see
     whether it's ALU or bandwidth.
   - Compare terrain draw counts with Sodium's in the same view; two-phase
     Hi-Z culling only if ours is higher.
2. **Pack compatibility (Iris parity):** the outline, weather, clouds,
   cracks and name tags draw over the pack's image; next is drawing them
   through `gbuffers_line`, `_clouds`, `_damagedblock` (weather is done),
   `_entities_translucent` (each needs its vertex format as a pack geometry
   and its own texture in the sampler set). Entities' LabPBR maps. Programs
   naga rejects already fall back to glslang.
   Before changing the translator, run the `fixture_packs` test (ETERNAL.md
   "Shader packs: custom images...").
3. **First review's remaining items** (checked against the code in memory
   `arch-review-plan`): compact per-quad terrain format and bitmask mesher
   (high render distances: done 2026-12-16 as 56-byte quad records, see ETERNAL.md "Terrain quad records"), Starlight-style light engine (lookups sped up instead, see "Light engine lookups"), lazy model
   baking, unified LOD for distant terrain, Vulkan 1.3 dynamic rendering /
   bindless.
4. **Second review (platform rewrites), verify against the code first:**
   crate split (done, 90%), protocol engine (done: 26.4 native, see
   ETERNAL.md "Protocol engine"), retained UI engine (started
   2026-12-16: `eternal-gui` has surfaces, a node tree with layout and a
   per-surface cache, and edits; F3 is built as nodes; HUD pieces, chat
   parts, every menu button and slider, and Settings rows and tabs are
   named groups plugins edit by id; next: text shaping/i18n), WASM plugins
   (done: `eternal-wasm` + `eternal-wasm-sdk`, see ETERNAL.md "WebAssembly
   plugins"),
   data-driven entity rigs (2026-12-16: 41 of 52 vanilla poses are
   `eternal-models/rigs/*.jpm` run by the CEM expression engine, each
   tested equal to the old Rust pose; the keyframe mobs' 44 animations are
   JSON in `eternal-models/rigs/keyframes`; only the ender dragon and elytra
   are still Rust; see ETERNAL.md "Entity rigs as data"), sandboxed plugins,
   out-of-process singleplayer, native audio mixer.
5. **Backlog (still open):** hosting a world for friends without a paid
   server (UPnP first, playit.gg fallback; the owner rejected a paid VPS);
   Windows RAM (1.8 GB vs 600 MB on Linux: compare working set with private
   bytes first); Fresh Animations parrot, allay, mooshroom and sheep;
   per-world singleplayer plugins in Create World (the owner's own
   "Tectonic" worldgen, via the native plugin API).
   Already built (don't redo): chat separator per server, Packet Fixer
   limits, Hotbar Height (Raised), book tools (Scholar), Mouse Tweaks
   gestures, Client Sort planning, voice chat (Simple Voice Chat protocol),
   tadpole model, Friends/LAN with `EC-` invite codes.
