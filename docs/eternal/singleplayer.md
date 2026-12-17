# Singleplayer

A world runs on a local server picked per world (Fabric by default, Paper,
Pumpkin or SteelMC), downloaded with the Java it needs (`eternal-localserver`).
Worlds from before that, with no `eternal-server.json`, run SteelMC in the
game's own process (`pomme-singleplayer`, `third_party/SteelMC`); no new work
is planned on that path, but its patches are described below so they are
kept when SteelMC is updated. Per-world server plugins are in
[plugins.md](plugins.md#server-plugins-per-world-singleplayer-only); Open to
LAN in [online.md](online.md).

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
- **Default Fabric mods** (2026-12-16): a bare, fast server. A Fabric
  world's server gets, from Modrinth (`addons::DEFAULTS`,
  `install_defaults`): Fabric API, spark (`/spark`), Lithium, FerriteCore,
  C2ME and ModernFix-mVUS (ModernFix's 26.x build). Checked together on a
  Fabric 26.4 server (starts in about 6 s). Moonrise is left out (unstable,
  conflicts with Lithium and C2ME), and so is anything that changes how the
  game plays (ServerCore, Alternate Current), though the add-on browser has
  them. Each default is recorded once in `eternal-server.json`
  (`defaults_given`), so one the player removes stays removed, a default
  added later reaches existing worlds, and one with no build for the
  world's version is skipped; a failed download (offline) is retried next
  start. Worlds from before keep `defaults_installed` for the first two.
  Paper bundles its own spark, and Pumpkin and SteelMC run no Java mods.
- **`/mods`** (Fabric): Paper's `/plugins` for Fabric. Lists the server's
  mods (top level only; not the game, Java or the loader); hover a name for
  its version, authors and description, click it for `/mods <id>`: ID,
  authors, description, license, bundled libraries, and clickable website,
  source and issue links. Source in `server-mods/eternal-mods-command/`
  (Java, compiled straight against the unobfuscated 26.x server jar by its
  `build.sh`); the 6 KB jar is embedded in the client
  (`eternal-localserver/assets/`, `tuning.rs`) and written into `mods/` at
  each start. 26.x checks command arguments and suggestions, so it uses the
  game's `StringArgument` and `ServerOnlyCustomSuggestion`.
- **Server tuning** (`tuning.rs`, `world.rs`, `process.rs`): new worlds'
  Java arguments are G1 tuned for a game server (Paper's recommended
  "Aikar's flags", checked on Java 25); worlds still on the old default
  move to them, edited ones are kept. `sync-chunk-writes=false` (chunks
  saved in the background, as vanilla singleplayer does) unless the server
  already chose. Paper, once its config exists: `optimize-explosions`,
  hopper `disable-move-event` and `prevent-moving-into-unloaded-chunks` on,
  applied once (`.server/.eternal-tuned`) so a setting the player changes
  back stays theirs.
- **Create World plays the world** (vanilla `CreateWorldScreen.onCreate`):
  creating goes straight in; the world list stays behind it.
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

## SteelMC in process (older worlds)

- **Singleplayer render distance** follows the slider in game: the embedded
  SteelMC server starts with its cap at 32 and its worlds' view distance
  (now atomic, a small patch in `third_party/SteelMC`) tracks the client's,
  as vanilla's integrated server does. Eternal ships its own updates, so
  the vendored SteelMC carries this patch; keep it when updating SteelMC.

- **Singleplayer: simulation distance, pause, threads, idle dimensions** (`pomme-client/src/singleplayer.rs`, `app/mod.rs`, `app/core.rs` `simulation_distance()`, `pomme-singleplayer/src/lib.rs`; SteelMC `World::{simulation_distance,set_simulation_distance}`, `World.empty_time`, `Server::{set_paused,is_paused}`, `eternal_options::lower_worker_priority`, `ChunkTicketStorage::should_keep_dimension_active`): the integrated server follows the Simulation Distance option, live, instead of the render distance (Steel sends no packet for the change, so the client's own copy stays at the login value). It freezes while a pausing screen is open (pause menu, F3+Esc, options from it), skipping whole ticks and owing none on resume; unlike vanilla it doesn't save on pause. One local player gets 1 packet worker, 1 chunk encoder and 2 `server-worker` threads (about 24 fewer threads on 32 cores), and the `rayon-gen` workers run at nice 5 on Linux. As vanilla's `ServerLevel.emptyTime`, a dimension with no keep-active ticket for 300 ticks stops ticking entities and block entities (weather, time, scheduled ticks and chunks still tick). Region files already close when their last chunk unloads (test `region_closes_once_its_last_chunk_is_released`). Test: `world/pause_singleplayer`.

- **Integrated server crash**: Steel's `chat!`, `command!` and `console!`
  macros panic without a console logger, which only its standalone server
  sets up, so the first chat message or logged command in singleplayer
  took the server down. Their lines now go
  to the client's log (`ClientLogLogger` in `pomme-singleplayer`). Test:
  `world/singleplayer_chat`.

- **Create World: Superflat, structures, bonus chest, hardcore** (client `WorldGenOptions` in the world sidecar `opts`, `singleplayer.rs`, the World tab; `pomme-singleplayer` `LaunchOptions.world`; SteelMC `eternal_options.rs`, the login hardcore flag in `player_lifecycle.rs`, spectator after a hardcore death in `respawn.rs`, a structures switch in `worldgen/generator/vanilla.rs`, `world/eternal_bonus_chest.rs` from `world/spawn.rs` on first spawn): World Type toggles Default/Superflat (vanilla's default flat preset), Generate Structures and Bonus Chest work, and Hardcore sends the hardcore flag so the client's hardcore hearts and death screen show. Large Biomes and Amplified aren't offered: Steel's overworld generator is transpiled from the default density functions only. Tests: `world/superflat_singleplayer`, `world/hardcore_singleplayer`, `cargo test -p pomme-singleplayer superflat`, Steel `eternal_bonus_chest`.

### SteelMC patches: commands and saves

- **Singleplayer: unlimited /fill and golems.** The integrated SteelMC server raises the `max_block_modifications` gamerule from vanilla's 32768 to the maximum for any world still holding the default (`raise_fill_limit` in `pomme-singleplayer/src/lib.rs`, run when a world opens); another value the player set is kept. A 3.5-million-block `/fill` takes about 4 s on the server tick. SteelMC had no golems, so it carries a patch: `entity/entities/mobs/golem` (iron, snow and copper golems: standing, wandering, damage, NBT; the iron golem fights back) and golem spawning in `CarvedPumpkinBlock.on_place` (`behavior/blocks/vegetation/golem_pattern.rs`, vanilla's pattern search in every orientation). Not done: the summoned_entity criterion, dispenser pumpkins, village, snowball, melting and copper-sorting AI. Keep the patch when updating SteelMC. Tests: `cargo test -p steel-core --lib -- golem pumpkins_complete`, in-game `world/golems_singleplayer`.

- **Singleplayer saves and /fill speed** (SteelMC patch): `chunk/chunk_map/persistence.rs` `save_all_chunks` keeps up to 64 chunk saves in flight instead of one at a time (writes stay ordered per region). `builtins/fill.rs` runs `/fill` under one gameplay chunk-lookup cache scope and reserves its update list, cutting a 3.5M-block fill from about 4.3 s to about 3 s; results are unchanged (`every_mode_across_chunk_and_section_borders`). Keep both when updating SteelMC. Audit: world create 0.26 s, reopen 20 ms, ~1,700 chunks/s generated, ~80 KB server RSS per loaded chunk; Steel's zstd `.srg` regions aren't vanilla-readable.

- **Singleplayer /particle, /spreadplayers, /place** (SteelMC patch: `builtins/particle.rs`, `place.rs`, `spreadplayers.rs`, `execution/particle.rs`, `place_args.rs`, `worldgen/template/live.rs`, `ParticleType::options_type_key()`): `/particle` in every vanilla form (no item components), `/spreadplayers` as vanilla's algorithm (a position in a chunk not fully loaded is re-rolled), `/place template` with rotation, mirror, integrity, seed and strict (bundled vanilla templates only). `/place feature`, `structure` and `jigsaw` are registered but fail with vanilla's message, since Steel's worldgen can only write to chunks while they generate.

- **Singleplayer /clone, /fillbiome, /forceload** (SteelMC patch: new builtins, `server/tests/region_commands.rs`, a `CChunksBiomes` packet, `chunk_map/forced.rs` and forced-ticket helpers in the chunk scheduler and ticket storage, `parse_column_pos`): `/clone` in every mode (replace, masked, filtered; normal, force, move; `from`/`to` dimensions) with block entities and vanilla's overlap rule and placement order; `/fillbiome` with `replace` (Steel stores biomes per 4×4×4 cell, so corners round to the cell grid and the count is in cells); `/forceload` add, remove, remove all and query, kept in the world's persistent FORCED tickets. Test: `world/region_commands_singleplayer`.

- **Singleplayer /data and /scoreboard** (SteelMC patch: `builtins/data.rs`, `scoreboard/{display,sync}.rs`, `execution/scoreboard_args.rs`, `steel-protocol` `c_scoreboard.rs`, `NbtPath::try_get`/`remove`/`update` in `steel-utils`, hooks in `run_loop.rs` and `player_admission.rs`): `/data get|merge|modify|remove` on blocks, entities and storage with full NBT paths (players refused, as vanilla); `/scoreboard` objectives, every display slot, scores, `enable` and all operations, synced with vanilla's objective, score and display packets and saved with the world. Stat, health and food criteria are stored but don't update on their own yet. Test: `world/data_scoreboard_singleplayer`.

### SteelMC patches: mobs

- **Singleplayer natural mob spawning, zombie, skeleton** (SteelMC patches: `entity/natural_spawner/{mod,caps,placement}.rs`, a call after the chunk tick in `World::tick_game`, `steel-registry/build/biomes.rs` `extract_natural_spawns` reading 26.x's `minecraft:gameplay/natural_mob_spawns` attribute; `mobs/hostile/{zombie,skeleton,sun_burn}.rs`, `ai/goal/ranged_bow_attack.rs`, exported `FleeSunGoal`/`RestrictSunGoal`): vanilla `NaturalSpawner` with per-category caps (`max × chunks / 289`) and per-player caps, the spawn-state count, three pack walks per chunk with vanilla distance, placement, light and collision checks, creatures every 400 ticks, `spawn_mobs`/`spawn_monsters` respected; only entity types Steel implements spawn. Zombie: melee, 5% babies, armour and the odd sword or shovel, burns in daylight without a helmet. Skeleton: bow attack (approach, strafe, 20-tick draw, 20/40-tick interval), flees the sun, spawns with a bow. Loot from the vanilla tables. Not yet: spawn costs and structure spawn lists, husk/drowned, reinforcements, door breaking, the skeleton's melee fallback, the bow-draw animation, helmet wear. Tests: `cargo test -p steel-core --lib -- natural_spawner`, `world/natural_spawn_singleplayer`, `world/zombie_attack_singleplayer`.

- **Singleplayer creeper, spider, enderman** (SteelMC patches: `mobs/hostile/{creeper,spider,enderman}.rs`, `ai/goal/mod.rs` exports `GoalControls` and `LeapAtTargetGoal`; client `entity/mod.rs` `is_climbing`, harness `lit`/`climbing`/`creepy` expects): creeper 30-tick fuse with vanilla's swell goal (starts within 3 blocks, cancels past 7 or out of sight), synced ignite/charged data, power-3 (6 charged) mob explosion honouring `mobGriefing`, falls add to the fuse, gunpowder from loot. Spider climbs walls through the synced climbing flag, is hostile only in the dark, leaps, and pushes straight at a target it can't path to (Steel has no wall-climber navigation). Enderman: vanilla's stare test with the carved-pumpkin exception, creepy and stared-at flags, teleports when hurt, in water or rain, dodges projectiles, takes and places `enderman_holdable` blocks under `mobGriefing`. Not yet: cat/ocelot avoidance, lingering clouds, flint-and-steel ignition, lightning charging, cave spider, jockeys, the enderman anger timer. Tests: `cargo test -p steel-core --lib -- creeper:: spider:: enderman::`, `world/{creeper,spider,enderman}_singleplayer`.

- **Singleplayer Nether mobs** (SteelMC `entity/entities/mobs/hostile/{zombified_piglin,ghast,piglin,magma_cube}.rs`, `objects/projectiles/large_fireball.rs`, one-line `// Eternal` hooks in `mobs/hostile/mod.rs`, `objects/projectiles/mod.rs`, `entities/mod.rs`): zombified piglins (fire immune, golden sword, neutral; hurting one angers every one in follow range for 20–39 s), ghasts (float to random points, charge 20 ticks, shoot a fireball that explodes with power 1 and fire, does 6 direct damage and can be hit back), basic piglins (melee, peaceful to players in gold armour, 20% babies) and magma cubes (sizes 1, 2, 4, jumping, touch damage, splitting into 2–4 smaller cubes), spawning from the Nether biomes' lists. Not yet: piglin bartering, crossbows, hoglins, zombification, universal anger, the ghast's ±4 block target height check. Tests: Steel `mobs::hostile`, `large_fireball`; `world/nether_mobs_singleplayer`.

- **Singleplayer villagers and trading** (SteelMC `entity/entities/mobs/passive/villager.rs` and `villager/` with `trades.json` flattened from vanilla 26.4's trade sets by `gen_trades.py`, `CMerchantOffers`, `SSelectTrade`, `MerchantKind`, `// Eternal` hooks in `java.rs`, `player_handlers.rs`, `kind.rs`, `menu/mod.rs`, `entity/mod.rs`): villagers stroll and look, take a profession from a workstation within 8 blocks, sync profession/type/level so clothes render, save `VillagerData`, `Offers` and `Xp` as vanilla does, and trade through the client's merchant screen: two trades a level, XP and level-up at 10/70/150/250, restock once a game day. Skipped: trades that need item modifiers (enchanted, maps, dyed, potions, stews), gossip and demand pricing, beds and schedules, breeding, raids, the wandering trader, biome villager types. Tests: `world/villager_trading_singleplayer`, Steel `cargo test -p steel-core --lib villager`.
