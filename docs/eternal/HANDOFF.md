# Eternal Client: handoff (2026-12-16)

For whoever continues this work (a person, or another AI agent). Read this,
then `ETERNAL.md` (an index of the topic docs in `docs/eternal/`: what the
client does and why) and
`docs/eternal/PERF_DECISIONS.md` (what was measured, kept and dropped).

## The project in one paragraph

Eternal Client is a Minecraft Java 26.4 client written in Rust with a Vulkan
renderer, started from PommeMC/Client and now its own project (Pomme's code
is reference only; keep its GPL notices; our license is GPL-3.0-or-later).
Singleplayer runs a downloaded server in its own process (Fabric by default;
Paper, Pumpkin or SteelMC per world). Goals: vanilla-faithful, fast
(Linux and Windows), not a PvP client. Shader packs are real Iris/OptiFine
packs from Modrinth (the built-in shader was removed on 2026-12-15). Branch
`eternal-client`, pushed to the owner's Forgejo (`origin`,
`repository.eterneon.net`); never push to `upstream` (Pomme's GitHub).

## Rules the owner set (keep them)

- Clean room: never copy code from Sodium, Iris, OptiFine, EMF/ETF,
  Continuity, shader packs or other mods. Study behaviour and docs, write our
  own.
- Test runs are headless (cage, or gamescope for 4K) and muted
  (`ALSOFT_DRIVERS=null`); never open a window on the owner's desktop.
- Never use the owner's real Minecraft account; tests use "Tester".
- Commit by feature, by explicit paths; push only to `origin` (key
  `~/.ssh/eterneon_ed25519`; push the SteelMC submodule first if it
  changed). `cargo fmt` reformats unrelated files: restore those before
  committing.
- Out of scope (owner, 2026-12-16): Fresh Animations, free hosting, LAN,
  anything SteelMC.
- Ideas that were measured and dropped go in `PERF_DECISIONS.md`, with the
  code in `docs/eternal/reverted/*.diff`.
- Machine limits: 31 GB RAM, one heavy build at a time,
  `CARGO_BUILD_JOBS=8`, no builds in `/tmp` (it is RAM).

## How to build, test and measure

Helper scripts live in `~/.cache/eternal-dev/helpers/` (outside the repo):

- `runit.sh <script ...>` runs in-game test scripts from `tests/ingame/`
  (without `.toml`) headless and prints PASS/FAIL. Logs and screenshots:
  `target/ingame/26.4/<script>/`. Six clients share one cage; harness
  clients start with VSync off (a hidden window with VSync on blocked in
  `vkQueuePresent`). Scripts wait with `expect = { synced = true }` and
  `resources = "ready"`, not guessed sleeps (2026-12-16: about 1,750 s of
  sleeps removed across 348 scripts), and point at slots with
  `cursor_to_slot`, not pixel positions. A rebuild of the test client takes
  about 15 s; a full run of all ~370 scripts about 30 minutes, so run only
  the scripts that cover a change.
  Known failures, the same before the 2026-12-16 wait rewrite:
  `ui/recipe_highlight` (step 15), `world/server_plugin_terrain` and
  `server_plugin_multiplayer` (saving on title), `ui/eternal_modrinth_browser`
  (no Settings button). `blocks/stonecutter` fails at step 52: its scroller
  drag uses pixel positions.
- `perfbench.sh build` builds `[profile.perf]` into
  `~/.cache/eternal-dev/pomme-client-head`; copy it to `pomme-client-base`
  before a change to compare. `perfbench.sh run base|head <tag> <scripts>`
  writes `~/.cache/eternal-dev/perf-results/<tag>/`. Prefix
  `RES=3840x2160` for 4K (headless gamescope) and `ETERNAL_PACK_STAMPS=1`
  for per-pass GPU times (pack passes, and distant terrain's `d_bound`,
  `d_setup`, `d_draw`, `d_hiz`, `d_trav`, `d_cull`, `d_cmd`; its blit is
  `distant`).
  - With `RES`, gamescope runs with `--expose-wayland` (set `GS_ARGS=` to
    turn it off), so the game presents over Wayland as on a desktop. On
    X11 inside gamescope, its Vulkan layer makes X11 round trips on every
    present: singleplayer measured about 2,000 fps there against 5,900 on
    Wayland (2026-12-18). Compare numbers only within one mode.
  - The build compiles the work tree: don't edit source while it builds.
  - Don't compile anything while runs go; it skews CPU numbers.
  - The desktop shares the GPU, so compare GPU ms per pass, not fps.
- CPU profiling: `samply` needs `perf_event_paranoid` <= 1 (root). Without
  it, `eu_sample.sh <out>` samples the optimized client's main thread with
  `eu-stack` (about 5 samples a second) during a `perfbench.sh run`, and
  `eu_top.py <out> <seconds>` sums self and inclusive time over the last
  seconds. For enough samples, copy the scene's script with a longer
  `frame_times` (90 s gives about 400).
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

Done on 2026-12-15 (see [shaderpacks.md](shaderpacks.md) and
[singleplayer.md](singleplayer.md), sections of that date):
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
  integer colortex formats, flat `normals` / black `specular`
  ([shaderpacks.md](shaderpacks.md) "Custom images, compute programs and
  `at_midBlock`");
- singleplayer on a downloaded server: Fabric (default), Paper, Pumpkin or
  SteelMC, per world, with Modrinth server mods, Java args, Adoptium Java
  and in-game config editing ([singleplayer.md](singleplayer.md)
  "Singleplayer servers").

Measured and dropped (details in `PERF_DECISIONS.md`): optimizing SPIR-V
compiler (glslang + spirv-opt), near-to-far terrain order, pack atlas
without anisotropic filtering.

## Crate split (done, 2026-12-15 and 2026-12-16)

`pomme-client` (~350k lines, one crate) is now 20 crates; what stays in
`pomme-client` (~34k lines) is the app itself: the main loop and its phases
(`app/`), the test harness, the CPU benchmarks, launch arguments and startup.
The crates, bottom to top: `eternal-core`, `eternal-image`, `eternal-http`,
`eternal-rhi` (Vulkan), `eternal-resources`, `eternal-audio`,
`eternal-modrinth`, `eternal-shaderpack`, `eternal-world`, `eternal-net`,
`eternal-models`, `eternal-bake`, `eternal-terrain`, `eternal-text`,
`eternal-game` (entities, physics, player, world state), `eternal-render`,
`eternal-client-services` (accounts, updates, data folders, Discord, logs),
`eternal-input` (keys, mouse, gamepad, touch, zoom), `eternal-net-client`
(the server connection, voice), `eternal-client-core` (the UI). Details per
crate are in [crates.md](crates.md).

Code names the crate that defines a thing (`eternal_game::player::...`),
not crate-root aliases; `~/.cache/eternal-dev/helpers/canon_paths.py`
rewrote about 2,150 paths mechanically, and `move_crate.py` moves modules
into a new crate. Where a module needed the whole app, the app-level function
moved into the client, or the module reads the app through a small trait or
hook (`LookInput`, `InputQuery`, `KeyNames`, `set_hotbar_hit_test`). Check
with `cargo check -p pomme-client --features test-harness --tests`
(seconds), the unit tests and ~5 in-game smoke tests.

Splitting `app/` further isn't planned: it is the program.

## Eternal Friends (2026-12-16; live, the default)

The owner's plan is `docs/eternal/FRIENDS_PLAN.md` (gitignored, theirs).
- **Wire types:** `eternal-friends-proto` (this workspace): sign-in, the
  WebSocket messages, presence privacy, invites, Ed25519 relay tickets
  (`sign` feature) and the relay's frame format.
- **Server and relay:** a separate local repository,
  `~/Documents/eternal-services` (`eternal-friends`: axum + SQLite;
  `eternal-relay`: plain TCP, tickets checked locally). Its README says how
  to run them; `cargo test --workspace` there runs the server against a
  stand-in Mojang session server, and a relay with a host and guests. Not
  pushed: the owner creates its Forgejo repo first.
- **Client:** `eternal-client-core/src/friends/eternal.rs`, the `eternal`
  value of `friends_backend`, the default since the server went up on the
  owner's VPS (2026-12-16; `LIVE = true`). A saved `options.json` naming
  `mojang` moves to `eternal` once (`friends_eternal_default`); `disabled`
  stays. It signs in through
  Mojang's session join (the token never reaches the friends server), keeps
  one WebSocket with backoff, maps snapshots and presence onto the Friends
  screen, and sends presence only on change. Unit tests and test-harness
  builds reach no server unless `ETERNAL_FRIENDS_URL` is set.
- **Checked against the live server:** `/health` answers, sign-in's
  `/v1/auth/challenge` and the `/v1/ws` upgrade pass the proxy (422 and
  401 without credentials). A real sign-in needs a Microsoft account join,
  so the owner's first launch is the end-to-end check.
- **Phase 4 done (79011c8e):** Share to Friends / Join / Invite through
  `eternal-relay` (online.md, "Sharing a world with friends"); checked live
  against a real relay and Fabric server with `examples/relay_e2e.rs`. The
  production relay must be running and listed in the friends server's
  `--relay` config for players to use it.
- **Chat (79011c8e):** Friends > Chats: direct messages and group chats of
  up to 10 (`friends/chat.rs`). The server side is the owner's (their other
  tool builds it in `eternal-services`); the client is untested against it
  until that's deployed.
- **Telemetry:** opt-in hooks done (online.md, "Telemetry"); the receiver is
  the owner's to deploy from `docs/eternal/TELEMETRY_SERVER_PROMPT.md`.
- **Next:** pin the services' proto dependency to a git revision.

## Stability and compatibility (2026-12-18; 0.1.12 to 0.1.17)

The owner moved the focus from frame rate to stability on many machines.
Done, each with its test or switch:
- Failure paths you can trigger: `ETERNAL_VK_MINIMAL=1` (the weakest
  driver limits), `ETERNAL_TEST_MAX_ALLOC_MB`, `ETERNAL_TEST_FAIL_ALLOC`
  (fail GPU allocations by label), `ETERNAL_TEST_DEVICE_LOST_SECS`,
  `ETERNAL_VULKAN_DRIVER=cpu`, `ETERNAL_TEST_NO_COPY_OUT=1` (a driver that
  can't copy from the window) ([tests/ingame/README.md](../../tests/ingame/README.md)).
- GPU: out of video memory (atlas, distant terrain, shader packs give way
  with a message), storage buffers within `maxStorageBufferRange`, a lost
  device saves and closes, no Vulkan loader starts on Mesa's lavapipe;
  shader pack programs the driver rejects (compute included) are skipped,
  pack features and storage formats are checked against the card, programs
  past its color-target or sampler limits are refused; swapchain copies
  only where supported; the graphics queue must run compute.
- Servers: packets fuzzed per version; values clamped to vanilla's ranges
  (health, painting size, effect level), Java-style wrapping math, images
  capped, 30 s read timeout as vanilla's.
- Packs: every number traced from pack file to a loop or allocation is
  bounded (variant weights, CTM tiles, animation frames, paletted
  permutations, sound event chains, fonts, shader pack buffers, dispatches,
  includes, expression nesting).
- System: settings recover per key, lock poisoning tolerated, lost audio
  device reopened, Windows renames retried past antivirus scans; checked on
  an old CPU without AVX (Nehalem VM), X11 through Xwayland, Windows in a VM
  on lavapipe.
- Frame thread: a read-only audit of what the loop can wait on; leaving a
  server with a pack, a pack pop, world deletion, links and closing the mic
  no longer block. The reload's reading half stays (145 ms on MineTanki;
  see PERF_DECISIONS).
- Launcher, updater and sign-in (0.1.15): HTTP timeouts; offline play
  with the stored account when Microsoft is unreachable (a refusal still
  asks to sign in); a refused keyring falls back to a 0600
  `accounts-fallback.json` in the data folder; one `rename_retrying`
  (`pomme-dirs`, ~5 s) used by installer, launcher and game; no
  self-update loop (launcher installs with a `build.json` are left to the
  launcher); updates probe the folder first; launcher installs swap each
  file in; local-server Java unpacks whole, asks Adoptium for musl
  builds on Alpine; Java gets relative paths (non-ANSI Windows user
  names); Linux install scripts quote the menu entry's path.
- Saved files (after 0.1.15): every file the client writes and reads
  back was audited for damage (cut short by a crash, garbage, an older
  or newer shape, unreadable). Lists are read entry by entry, settings
  key by key over defaults; an unreadable file is copied to
  `<name>.unreadable` before anything can be saved over it; writes go
  through a temp file and rename. Covered: servers.json, per-world
  eternal-server.json (kind falls back to what the server folder holds)
  and pomme_level.json, friends E2EE key and pins, per-server presets,
  plugins.json (unreadable keeps added plugins off), server.properties,
  voice.json, zoom.json, chat history, settings profiles (index rebuilt
  from files), log rotation. Left: launcher.json (two toggles and the
  selected account; low harm).
- Hostile server data (after 0.1.15): an audit traced server-reachable
  panics, hangs and huge allocations from the packet read. Fixed: NBT
  lists of tag 0 refused (vanilla ListTag), text visits budgeted
  (nested `%1$s` translations), dimension height/min_y checked as
  vanilla DimensionType, particles per packet capped, command tree usage
  depth capped, parse visits budgeted and validation made linear (Kahn),
  block entity coordinates wrap, network threads 8 MiB stacks. Checked
  safe: frame and decompression caps, Reader lengths, palettes, maps,
  containers, merchants, chat signatures.
- Window and display (after 0.1.15): 0x0 surfaces skip frames (Windows
  minimise), SURFACE_LOST rebuilds the surface (`App::recover_surface`,
  5 tries then a message), Fullscreen takes the native resolution and
  is borderless on Wayland, refused cursor grabs retry each second, the
  splash rebuilds on out-of-date, window failures show a message box.
  After 0.1.18: VSync paces limits down to 0.65 x refresh (120 on 165/180
  Hz) and the setting's limit when the refresh rate is unknown; exclusive
  Fullscreen uses the desktop's current mode and is left on quit (X11
  restore); F11 toggles Windowed and the last full-screen mode; the
  cursor lock is redone after a mode switch; focus loss minimises
  exclusive fullscreen (GLFW auto-iconify). Wayland is now read from winit's
  backend (`display_mode::set_wayland`). Given `--width`/`--height` are
  pixels as vanilla's (the default 854x480 stays logical).
  GPU startup (audit 2026-12-18): system-driver create failures try the
  next card (`PICKED`/`SKIPPED` in context.rs); `ETERNAL_GPU` override;
  a per-card marker (`note_starting`, in ~/.cache/eternal-client or temp)
  counts starts that never reached `renderer_ready`, which now runs after
  the 4th submit; two in a row skip the card until its driver version
  changes. The Windows probe child scores cards as the game does
  (`card_score`). Left from that audit: no retry with implicit layers off;
  built-in pipeline/framebuffer/descriptor creation panics on failure
  (vulkan/mod.rs). GpuOnly allocations that hit OutOfMemory now try
  another heap the resource allows (pomme-gpu-allocator).
  Environments (audit 2026-12-18): Java short path / does-not-run marker,
  _JAVA_OPTIONS kept from servers, Latin-1 server.properties, read-only
  fails fast, launcher opens detached, Windows locale for Japanese glyphs,
  telemetry scrub, args_os in main. Left: libudev and libdbus are hard
  links (gilrs, keyring), so minimal containers can't start the zip; the
  profile path and shader pack option files go through lossy UTF-8.
  Secure chat (audit 2026-12-18, all fixed): repeated ADD_PLAYER keeps the
  entry (vanilla putIfAbsent); ChatState::new_chat_session on login and
  reconfiguration flushes the delay queue and drops the last session's
  marks; F3+D flushes rather than clears; an undecodable player_chat tail
  is counted and shown as a validation error; plugin chat goes through
  ChatState::plugin_line. A join waits up to 5 s for ProfileKeyServices
  (`wait_loaded`), refetching after a failed start.
  Open: on Wayland winit reports neither minimised nor occluded, so a
  hidden window keeps rendering (VSync Off) or may block in present
  (FIFO). `window.pre_present_notify()` before present would let winit
  pace redraws by frame callbacks; untested on a real compositor, so not
  done.
- GPU compatibility (after 0.1.15): Vulkan 1.1 devices accepted (packs
  compile for SPIR-V 1.3 there; test with `ETERNAL_TEST_VULKAN_1_1`);
  Rgba16Unorm and Rg11b10Float checked before packs use them; a warning
  names GPUs passed over for the CPU driver. Open: Intel Haswell and
  older on Windows have no Vulkan driver (CPU only; needs another
  backend); GCN1/2 on Linux kernels binding `radeon` land on lavapipe
  (could suggest `amdgpu.si_support=1`); D32 depth has no D24 fallback
  (mobile only).
- System differences (after 0.1.15): non-ASCII world names go through
  server.properties (Windows code page), servers outliving the game are
  closed (Windows job) or stopped at the next start (Linux pid file),
  cached Java re-checked, `JAVA_TOOL_OPTIONS` parse, antivirus-safe
  renames for downloads, unwritable game folder says so, local time via
  `eternal_world::local_time`, Modrinth names Windows refuses made safe.
  A symlinked world folder is launched by its real path on Unix (`..`
  went through the link). Open: Temurin's tar on exFAT/FAT.
- Audio (after 0.1.16): no device at start retried every 5 s; decoder
  panics contained per file; sample rates outside 1-384 kHz refused;
  unstreamed sounds past 120 s streamed; failed decodes remembered;
  looping sounds may start silent (minecart rumble); microphone reopened
  when unplugged or missing; total/16 sources kept for voice speakers;
  Voice tab lists devices on a thread. Open: the worker join on restart
  and quit has no deadline; `tick()` on every play is O(active).
  `voice/voice_singleplayer` fails on purpose-free grounds: it expects
  SteelMC's voice host, and worlds now open on Fabric (SteelMC is out
  of scope).
- Input (after 0.1.16): wheel deltas accumulate into steps; IME allowed
  on desktop with commits typed (preedit isn't drawn yet, candidate list
  placed bottom-left); key names follow the layout; absolute-position
  mice (tablets, RDP, VMs) differenced into motion; pads ignored while
  unfocused, dropped on disconnect, picked only by real use; F5 only in
  play.
- Connection environments (after 0.1.16): server pack downloads 30 min
  total; 20 s per-address connect; 6 pings at once; addresses trimmed,
  scheme stripped, punycode; sign-in statuses checked (429, HTML,
  clock); expired tokens refreshed in the background; Friends websocket
  timeout, visible failure, 401 backoff, keepalive; relay races IPv4
  first. The startup update can be skipped
  after 15 s (`install.rs` `skippable`); the Friends websocket tunnels
  through an `HTTPS_PROXY`/`ALL_PROXY` HTTP proxy (`friends/eternal.rs`
  `connect_ws`), as sign-in already did through reqwest.
- Resource packs (after 0.1.16): atlas past 8192 sprites (block sprites
  numbered first; later ones missing in terrain only); startup marker
  turns saved packs off after a load crash; BOMs skipped; repaired zip
  copies hidden; server pack cache pruned to 20. Open: a runtime reload
  panic leaves resources and renderer on different packs; an atlas past
  the GPU's size limit drops small sprites rather than shrinking large
  ones; Windows junctions count as symlinks. (Lang `%d`/`%f` become
  `%s` as vanilla does: `lang.rs` `normalize_specifiers`.)

- Long sessions, data folders and the local server (after 0.1.16, for
  0.1.17): GPU resources freed while minimised; voice decoders of idle
  senders dropped; server distant-terrain caches pruned to 2 GB (oldest
  worlds first, on join); local server memory fitted to the machine,
  tied to the client's lifetime on Linux (PDEATHSIG), named exit causes,
  required Java remembered per version, `java -version` limited to 10 s,
  downloads cancelled with the world; options/servers/accounts/shader
  settings tolerate a BOM and keep an unreadable copy; a second window
  on one folder is read-only and doesn't update; damaged asset index
  reinstalled; first-run failure names its cause; update cleanup only
  removes `<file>.old` beside `<file>`. Signed-in players with Mojang
  unreachable open Fabric/Paper worlds offline (player files moved to the
  offline UUID and back, `players/eternal-offline-session.json`); server
  pins and chat history keep an `.unreadable` copy; failed saves show a
  system toast. No home folder (no `$HOME`, no passwd
  entry) keeps data beside the executable, else in the temp folder. A Fabric
  start that fails on a mod (Fabric's "- Mod 'X' (id)" or "Mixin apply
  for mod id") removes the add-ons whose jar id it names and starts once
  more, with a toast (`addons::remove_blamed`).
- Voice compatibility (after 0.1.16): Simple Voice Chat 21 and 20 (21
  asked first, 20 on SVC's incompatible line or 4 s of silence), audio
  per channel id, SRV peer address and bare-port voice hosts, handshake
  restarted after a proxy server switch, groups and categories tracked;
  Settings > Voice Chat lists, joins, creates and leaves open groups. Plasmo Voice 2.x: `pomme-voice/src/plasmo/`
  (crypto, Java wire codec, UDP session tested against a fake server);
  the game-connection handshake is done and tested against a fake server (`voice/plasmo.rs` test). A review fixed the order (UDP opens on Connection; Plasmo sends Config only after the first ping) and the play-phase routing (`voice_wire.rs` now passes `plasmo:voice/v2`). Voice channels are registered only with servers that announce them (`minecraft:register`), with a 3 s probe for servers announcing none. Server-plugin audit (2026-12-18) left open: the brand is `eternal-client` (vanilla sends `vanilla`; brand-whitelist plugins may flag it: the owner's call), `client_information` always sends particles All and listing on. 26.4 transfer properties and the SRV origin (`_o`) now ride in the handshake host as vanilla 26.4 does (`resolve.rs` `intent_host`). Nothing has
  been tested against a real SVC 2.7 or Plasmo server (no downloads were
  allowed overnight): the first thing to do with a real server.

Left: placed copper golem statues don't draw (models exist, statue poses
need `tools/model-gen`); full recovery from a lost GPU device (it closes
cleanly now); the MSI installs per machine (a per-user MSI would install
without admin rights, but changes where existing installs live: the
owner's call); the updater deletes the previous build's `.old` files at
startup, so a release that crashes on start can't roll back by itself;
Bedrock asset lists use GitHub's unauthenticated API (60 an hour per IP);
`world/pause_singleplayer` fails on SteelMC (out of scope).

## What to do next, in order

1. **Pack speed, toward Iris's ~4.2 ms.**
   - `copy_depth_flipped` (a full 4K depth copy) now runs only on frames
     something drawn over the pack's final image needs its depth
     (`late_pack_draws_need_depth`): name tags, chunk borders, hitboxes,
     the world border nearby, and what the pack doesn't draw itself. Name
     tags and world text already draw through `gbuffers_entities_translucent`
     (7be24711), so an ordinary frame skips the copy.
   - Composite #1 (0.61 ms) and deferred: profile with RGP/RADV to see
     whether it's ALU or bandwidth.
   - Compare terrain draw counts with Sodium's in the same view; two-phase
     Hi-Z culling only if ours is higher.
2. **Pack compatibility (Iris parity):** done 2026-12-16: `gbuffers_line`
   (block outline, including Iris core-profile names), `gbuffers_clouds`,
   `gbuffers_damagedblock`, weather, entity LabPBR maps, name tags and
   world text, and distant terrain through `dh_terrain` / `dh_water`
   ([shaderpacks.md](shaderpacks.md) "Distant terrain under a shader
   pack").
   Before changing the translator, run the corpus test (`just
   shaderpack-corpus <dir>`: 258 of 258 programs compile for Complementary,
   Solas and Ethereal).
   The band of sky where the chunks end under Complementary is fixed
   (d8b3cf43, `world/shaderpack_distant_seam`).
3. **Architecture:** nothing left. Measured and not built: Vulkan 1.3
   dynamic rendering and bindless (under 1.5% of CPU samples in the busy
   hub, and pack frames are GPU-bound); lazy model baking (40 ms and 10 MB at most, see
   `PERF_DECISIONS.md`); one depth buffer shared by distant terrain and
   chunks (needs reversed depth renderer-wide for 0.29 ms at 18.7 MP,
   about 0.03 ms at 1080p; the owner chose to leave it, 2026-12-16; the
   bound pass was cut 0.25 -> 0.09 ms instead). Done: 56-byte terrain quad records,
   light engine lookups, crate split (90%), protocol engine (26.4 native),
   retained UI engine (`eternal-gui`; F3, HUD, chat, menus and Settings are
   named groups plugins edit; text shaping and translations done), WASM plugins, entity
   rigs as data (all of them; the ender dragon and elytra since 5ee1b495).
4. **CPU (2026-12-16):** vanilla terrain at render distance 16 runs about
   7,000 fps, CPU barely visible. The busy-hub scene
   (`perf/eternal_lobby_heavy`) went 723 -> 860 fps by posing each mob once
   (armour and held items reuse it) and sizing the render list. What's left
   there is spread out: GPU uploads (`write_at`, ~7%), name tags (~8%),
   building each entity's render info (~7%), arm frames for held items.
   Joining (2026-12-16): cached server packs are trusted by size and time
   instead of re-hashed; a re-sent pack already loaded (a proxy's lobby
   switch) answers without reloading. Checked and not worth building: a
   bigger opening chunk budget, caching known-pack NBT (2 ms), moving
   language/sounds off the main thread, tick shedding. See
   `PERF_DECISIONS.md`. RAM: font sheets decode on demand (-96 MiB with
   MineTanki); distant terrain keeps 16x16 sprite copies.
   **Singleplayer vs vanilla (owner's numbers, 2026-12-17): explained.**
   866 fps against vanilla's 2,228 with the GPU at 0.13 ms was AMD
   Anti-Lag's per-frame wait, on since a Mesa update started offering it;
   it is opt-in now (busy hub 663 -> 870 fps, singleplayer 1,318 ->
   2,180). `frame_times` reports the CPU split (`cpu: update ..,
   outside ..`) to catch this kind of thing. Profiled with samply
   (`perf_event_paranoid` -1, which takes sudo and resets on reboot):
   text vertices in cached system memory and mob sizes by id took the busy
   hub 857 -> 980 fps; round 2 (tag text written once, boxed phase
   state, integer sprite mix, pose scratch, sorted pose memo) took it to
   1,128 fps with 1% lows 498 -> 668. Parallel posing was tried and
   dropped (rayon's spinning workers: 1,119 -> 414 fps). No single cost
   dominates now; next there: name tags placed on the GPU, or skinning in
   the vertex shader; see `PERF_DECISIONS.md`.
5. **Backlog:** Windows RAM (1.8 GB vs 600 MB on Linux: compare working set
   with private bytes first); per-world plugins in Create World: covered
   by Create World's Server tab (Fabric, the default, with server-side
   Modrinth mods per world). Tectonic qualifies (server required, client
   optional) and has Fabric builds up to 26.3, so a 26.3 world takes it.
   Eternal's own per-world server plugins run only in SteelMC, out of
   scope (2026-12-16).
6. **Waiting on the owner:** a MineTanki F3 screenshot (the map didn't load
   on the server; not reproduced locally, see
   `tests/ingame/world/minetanki_map_pieces.toml`), the Discord
   Application ID, making the Forgejo repo and releases public (for the
   updater), the friend's feedback on the Windows MSI.

## UI polish follow-ups (2026-12-18)

- Button labels that don't fit only scroll where a caller passes
  `LabelScroll` (about 10 sites). Vanilla scrolls every overflowing label.
  Doing it everywhere needs text width without a closure: publish the
  menu pipeline's `GlyphMap` (Arc) and measure in `push_widget_label`.
  Matters most for long translations.
- Friends: controller reach for row actions (arrow keys and Enter work;
  the DPad does not pick rows yet).
- Singleplayer (review 2026-12-18): Game Rules, Experiments and Data Packs
  in Create World's More tab are still greyed out; Create World's buttons
  take no keyboard focus (its Tab cycles the text fields).
- Local servers are ready once they answer a status ping
  (`eternal_localserver::process::answers_status`), not at "Done": a vanilla
  server closes status requests until its first tick, and joins made in
  that window under load were closed. `world/pause_singleplayer` and
  `world/data_scoreboard_singleplayer` still fail, on SteelMC (dropped
  scope).


## Modrinth browser for server add-ons (2026-12-18)

- `eternal_modrinth::api::Kind` has `ServerMod` and `ServerPlugin`.
  `extra_facets()` adds the loader category and, for mods, the
  server_side/client_side facets the old picker used; `versions_of` filters
  by loader.
- World settings' Mods.../Plugins... open the shared browser
  (`open_modrinth`) with `game_version` set to the world's version. Add and
  Remove go through `toggle_addon` (queued for a new world, installed through
  `eternal_localserver::addons` for an existing one). No folder hash scan for
  these kinds. Done returns through `leave_server_subpage`.
- The old `Screen::WorldAddons` picker is deleted;
  `eternal_localserver::addons::search` has no caller in the client now.
- Server list: two columns of `ROW_W` rows when `2*ROW_W + 4 + 16` GUI px
  fit (`servers.rs` `cols`); at vanilla's auto GUI scale most windows still
  get one column.
- Test: `world/server_mods_browser` (fixture server mod `fixspeed`).

- 2026-12-19 keyboard polish: the pause menu has Tab/Enter focus (`ui::pause::PauseFocus`). While paused, `App::window_event` hands Tab and Enter to the menu key flags, because raw in-game keys can be read on more than one update. Direct Connect, Add/Edit Server and Create World use `form_tab` (text fields, then buttons); Enter creates the world. The config editor's Esc warns once before discarding edits. Esc ends a chat search before closing chat. One Esc leaves a Friends conversation.
