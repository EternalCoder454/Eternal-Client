# Performance decisions: what was kept, what was dropped, and why

This file is for reviewers. It lists every performance idea from Eternal
Client's audits 5, 6 and 7 (2026-12-14 and 2026-12-15). For each one it gives:

- what was tried;
- the measurements;
- whether the code was kept;
- where the code of a dropped attempt can be read.

ETERNAL.md describes the shipped features. This file covers the reasoning,
especially for ideas that are **not** in the code.

## How things were measured

- **Builds:** optimized `[profile.perf]` builds through
  `~/.cache/eternal-dev/helpers/perfbench.sh`. A base and a head binary are
  built from the same tree, with only the change toggled. Each scene runs at
  least twice.
- **Scenes:** `tests/ingame/perf/*.toml`, run headless at 1280x685. The
  `frame_times` report gives fps, 1% lows and per-pass GPU timestamps.
- **GPU-bound scenes:** `perf/eternal_gpu_heavy` (vanilla),
  `perf/eternal_gpu_heavy_classic` and `_vivid` (built-in shader), and
  `perf/eternal_gpu_heavy_pack` (Complementary Reimagined, a git-ignored
  fixture).
- **Pixels:** changes meant to be invisible are checked with
  `compare -metric AE` against a base-vs-base pair, because two runs of the
  same build differ slightly (time-driven clouds and foliage wind). Diff
  regions were inspected by eye.
- **Rule:** an idea is kept only if it measurably helps. Anything that changes
  pixels becomes an option, and the user decides its default.

The most important finding: **terrain is already cheap in this client.** In
the vanilla heavy scene, the terrain pass is 0.21-0.22 ms of about 0.47 ms of
GPU time. The existing GPU cull (frustum, cave-visibility graph, back-facing
face groups) leaves little to remove. The real costs are the built-in shader's
G-buffer, lighting and shadow passes, and shader packs. That is why most
terrain ideas below were dropped.

## Kept

| Item | Result | Where |
|---|---|---|
| Atlas UV resolved per vertex (audit 7 item 1) | Vanilla terrain 0.24 to 0.22 ms GPU, +5-10% fps; Eternal Classic native shadow 0.32 to 0.30 ms, about +2% fps. Vanilla pixels identical within noise. | `shaders/atlas_sprite.glsl` (`atlas_sprite_uv`, `sample_atlas`), `chunk.vert`, native G-buffer and shadow shaders; commit bac75ece |
| Shadow Updates, Smart by default (audit 7 item 7) | The built-in shader reuses its shadow map while nothing that casts shadows changed: shadow 0.30 to 0.01 ms, Eternal Classic 616 to 751 fps standing still. No stale shadows after block placement, time change or teleport. The map is never reused more than 2 blocks from where it was drawn. | `renderer/native_shader/shadow_cache.rs`; commits 5fac65fd, e70dcac8 |
| `LivingEntity` 3136 to 1168 bytes (audit 5) | Rare per-mob state boxed behind `entity::rare::Rare<T>`; equipment is a boxed slot array. | `entity/rare.rs`, test `living_entity_size` |
| Mesher snapshot as fixed arrays (audit 5) | 2-5% faster meshing where it moved (caves 1.16 to 1.13 ms, glass 1.90 to 1.80 ms); mesh hashes unchanged. | `renderer/chunk/mesher.rs` |
| Particle culling, Unfocused FPS (audit 6) | See ETERNAL.md. | `particle/cull.rs`, `ui/menu/unfocused_fps.rs` |

## Dropped, with reasons

Each diff in `docs/eternal/reverted/` applies against the commit named for its
item.

### Audit 7 (2026-12-14/15, big-multiplier ideas)

- **Item 2: front-to-back draw order after the GPU cull.** Dropped: no gain.
  - *Idea:* `cull.comp` appends draws with an atomic counter, which loses the
    CPU's near-to-far sort, so early-Z might reject less overdraw.
  - *Tried:* each arena's sections split into 4 distance buckets, drawn bucket
    by bucket across arenas.
  - *Result:* the terrain stamp moved 0.24 to 0.23 / 0.21 ms, the native
    G-buffer 0.72 to 0.73 ms and the pack G-buffers 1.40 to 1.38 ms, all
    within noise. Overdraw is not what these passes wait on.
  - *Code:* `reverted/cull_order.diff` (base 3084cb5f).
- **Item 3: shader-pack shadow culling.** Dropped: changes nothing for real
  packs.
  - *Tried:* honouring `shadowDistanceRenderMul` and `entityShadowDistanceMul`
    from `shaders.properties` (Iris semantics), and frustum-culling shadow
    block entities.
  - *Result:* Complementary Reimagined sets `shadowDistance` 192 and neither
    multiplier, so the distance part does nothing for it. The pack shadow
    stamp was identical (0.78 ms and 0.64 ms, base and head); pixel diffs were
    within noise.
  - *Worth re-applying* if a pack that does set `shadowDistanceRenderMul`
    matters. The TODO in `renderer/mod.rs` still marks the spot.
  - *Code:* `reverted/shadow_cull.diff` (base 3084cb5f).
- **Item 4: Hi-Z occlusion culling.** Measured, never built.
  - *Reason:* the terrain pass is 0.21-0.22 ms, under the 0.3 ms bar where a
    depth pyramid and a second cull phase could pay for themselves.
  - *Design note, if reopened:*
    - add a phase uniform and a visible-last-frame bit in `cull.comp`'s
      section meta;
    - phase 1 draws last frame's visible set;
    - `hiz_reduce.comp` builds a max pyramid;
    - phase 2 tests the remaining boxes;
    - boxes crossing the near plane or the screen edge count as visible;
    - shadow views keep today's cull.
- **Item 5: greedy meshing.** Measured, never built.
  - *Measured:* a counting pass over the mesher's real output. Strict equality
    (all corners' light, AO and tint, and UV orientation) removes only 24% of
    quads (caves 6%, ocean 63%). The rest is blocked by AO/light/tint
    differences (about 24 points) and by random block rotation on grass,
    stone, sand and others (about 24 points).
  - *Cost and benefit:* the saving is about 20 MB of vertex memory at render
    distance 32 (about 1.4% of peak VRAM) and no GPU time. Building it would
    take 2-3 days: a merge pass, a per-vertex tile count (the 16-byte vertex
    has no spare bits) and `fract()` tiling after the per-vertex atlas resolve
    from item 1.
- **Item 6: distant terrain AO.** Dropped: AO is a small part of the distant
  pass.
  - *Part A, cheaper maths:* a rotated constant Vogel disc instead of per-sample
    trig, and one scalar for position reconstruction. Pixels matched, but GPU
    time was identical: the pass is bound by its about 20 depth fetches per
    pixel, not by arithmetic. Code: `reverted/distant_ao.diff`.
  - *Part B, a High/Low/Off option:* with distant terrain filling the view,
    Off saved only 0.04-0.05 ms and Low 0.01-0.02 ms. The 0.20 ms `distant`
    stamp is mostly the terrain draw. Not worth a setting. Code:
    `reverted/distant_ao_option.diff` (base 5fac65fd; this diff also contains
    a few unrelated Shadow Updates hunks in shared option files, which are
    already in the tree).
- **Item 8: entity animation LOD.** Measured, never built.
  - *Measured:* posing every entity in the busy lobby scene costs about
    0.055 ms per frame. No perf scene poses anything beyond 32 blocks;
    `terrain_and_entities` spends about 0.002 ms per frame on far entities.
  - *Reason:* nothing for an LOD to save.

### Audit 6 (2026-12-14)

- **Ambient animate-tick lookups:** skipping sections without such blocks (about
  1300 lookups a tick). No measurable gain. Code: `reverted/ambient_ticks.diff`.
- **Dropped without code worth keeping:**
  - *Skipping the shader-pack opaque-depth copy:* Complementary reads
    `depthtex1`, so nothing was skipped.
  - *`Discard` stores on pack depth:* every pack depth is read later.
  - *Sky after terrain, 4-vertex entity shadows, a shared camera uniform:* 18
    writes of about 1 KB, under 0.02 ms.
  - *Uploading only visible animated sprites:* uploads already read 0.00 ms.
  - *Network scratch buffers:* inbound packets already allocate once.
- *Note:* the perf scenes were CPU-bound at the time, which is why GPU-heavy
  scenes were added for audit 7.

### Audit 5 (2026-12-14)

- **Frame pacing:** advancing the limiter's `last_frame` to the target time,
  plus a 50 us `PR_SET_TIMERSLACK`. Linux's default slack is already 50 us, and
  `perf/eternal_capped_144` read 144.0 fps either way, with 1% lows 97.3
  against 95.5. No gain. Windows needs nothing: std's `sleep` uses a
  high-resolution timer.
- **Chunk packets on tick frames ("packet lanes"):** holding chunk and block
  packets in an ordered queue once the 3 ms chunk budget is spent, even on
  frames that owe a tick. An A/B of the same build showed no consistent gain
  (`perf/eternal_grow_distance` worst frames 38.6/16.4 ms on against
  14.3/17.1 ms off). It also risks packet-order bugs. Code:
  `reverted/packet_lanes.diff` and `reverted/packet_lanes.rs.txt`.
- **Direct palette conversion for the distant-terrain preview:** tested equal
  to the wire round trip, but measured 14 us a section against 1-4 us for the
  round trip (the server's writer packs whole words). Not kept.
- **`MAX_FRAMES_IN_FLIGHT` 3 to 2:** `perf/eternal_shadow_pack` 1% low fell from
  260 to 210-229 fps; the lobby was flat. Stays at 3.
- **`target-cpu=native`:** no gain, and glass meshing about 20% slower. Opt-in
  only (`ETERNAL_NATIVE=1`).
- **PGO:** meshing 15-20% faster but no clear fps change. Opt-in only
  (`just pgo`).

## Where to look next

These are the remaining real costs, measured in the GPU-heavy scenes:

- the built-in shader's G-buffer pass (about 0.6-0.7 ms, shading-bound) and its
  deferred lighting;
- shader-pack passes: Complementary's composite stack, and its water stage
  through stacked glass (about 9.5 ms in the glass view, which is the pack's
  own cost);
- pack shadow passes for packs where Shadow Updates cannot apply, because
  their shadow pass also draws entities and uses its own matrix.
