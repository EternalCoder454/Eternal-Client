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
2026-12-15, about 193 fps / 5.05 ms after that day's work. The owner sees
240-250 fps with Iris on Fabric, so the target is about 4.2 ms.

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
- settings apply while the options screen is open; Zoom is built in.

Measured and dropped (details in `PERF_DECISIONS.md`): optimizing SPIR-V
compiler (glslang + spirv-opt), near-to-far terrain order, pack atlas
without anisotropic filtering.

## Crate split (in progress, started 2026-12-15)

The owner asked for `pomme-client` (~350k lines, one crate) to be split.
Done so far, each re-exported at its old module path so callers didn't
change (details in `ETERNAL.md`, "Crate split"): `eternal-shaderpack`,
`eternal-image`, `eternal-rhi` (Vulkan layer), `eternal-http`,
`eternal-modrinth`, `eternal-resources`, `eternal-core` (components,
shrink, util, attribute, mob_effect, version), `eternal-audio`. About 31k of
~340k lines out (client now ~309k); staged as 2d491e22.

The recipe that worked for each: `git mv` the folder to
`<crate>/src` (`mod.rs` -> `lib.rs`); rewrite `crate::<module>::` to
`crate::` and other client paths to the new crates; `pub(crate)` ->
`pub`; in the client replace `mod x;` with `use eternal_x as x;`; give
the crate the client's dependencies it uses; `#[cfg(test)]` helpers the
client's tests call go behind a `test-util` feature (a client
dev-dependency); harness-only code behind `test-harness` (forwarded by the
client's `test-harness` feature); build-script cfgs (`mobile`,
`vulkan_loaded`) and `include_bytes!` paths need their own copy/rewrite.
Check: `cargo check -p pomme-client --features test-harness --tests`,
the unit tests of the client and the crate, then an in-game test that
touches it.

Next waves (the rest is tangled; each needs a cycle broken first):
1. **World core**: `position.rs`, `world/block` minus model baking
   (`mod.rs`, `block_state_table.rs`, `condition.rs`, `sound.rs`,
   `chest_items.rs`, `data/`), `physics/block_shape.rs`, `world/chunk.rs`,
   `world/light/`. Blocker: `position.rs` uses `Direction` from
   `world/block/model.rs`; move `Direction` into the core first. The block
   registry needs `world::level::LevelContext`.
2. Then `renderer/distant`, the chunk mesher, `particle`, `physics`.
3. `net` <-> `ui` and `renderer` <-> `entity`/`world` are mutual: split
   them by moving shared types down into the core crates, or traits.

## What to do next, in order

1. **Pack speed, toward Iris's ~4.2 ms.**
   - Terrain (1.45 ms) is fragment-bound pack shading; check whether the
     cutout layer (leaves, grass) can get early depth testing where the pack's
     alpha test allows it, and compare draw counts with Sodium's.
   - Shadow terrain: if the frustum-plane culling didn't help, add the
     silhouette-edge planes (the full "extruded view frustum").
   - Composite #1 (0.61 ms) and deferred: profile with RGP/RADV to see
     whether it's ALU or bandwidth; check buffer formats it touches.
2. **Pack compatibility (Iris parity):** real `image.*` storage images and a
   `shadowcomp`/compute stage (Solas's coloured light, Complementary's
   COLORED_LIGHTING), `IRIS_FEATURE_FADE_VARIABLE` (chunk fade), LabPBR
   `_n`/`_s` atlases, `gbuffers_clouds`.
3. **First review's remaining items** (checked against the code in memory
   `arch-review-plan`): compact per-quad terrain format and bitmask mesher
   (high render distances), Starlight-style light engine, lazy model
   baking, unified LOD for distant terrain, Vulkan 1.3 dynamic rendering /
   bindless.
4. **Second review (platform rewrites), verify against the code first:**
   crate split, data-driven multi-version protocol, retained UI engine,
   data-driven entity rigs (vanilla + CEM), sandboxed plugins,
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
