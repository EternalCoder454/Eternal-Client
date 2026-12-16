# Protocol and networking

The client speaks Minecraft 26.4 natively and translates older servers'
wire formats to it. Protocol code with no client state is in `eternal-net`
(`translate/`, `commands.rs`); generated tables in `pomme-protocol`,
`pomme-registry`, `pomme-item`; the connection and packet handling in
`eternal-client-core/src/net/`.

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

## Joining, transfers and per-server versions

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

- **Server transfers and cookies** (`net/cookies.rs`, `app/mod.rs` `transfer`): the client follows the server's `transfer` packet (game and configuration phases) as vanilla 1.20.5+ does: it leaves, reconnects to the new host:port with the Transfer handshake intent through SRV/DNS and the normal session join, and carries its cookies over. `store_cookie` is kept (max 5 KiB) and `cookie_request` is answered from them in login, configuration and game; before, `transfer` and `store_cookie` were ignored, so hubs that move players this way (Minekeep's "Sending you to ...") left them stuck. Test: `net/eternal_transfer`.

- **Per-server protocol from the server's own complaint** (`net/protocol_hint.rs`, `app/rejoin.rs`): when a proxy says "Incompatible client! Please use 26.4" (also "Outdated client/server", or a bare "Please use 1.21.4"), as system chat or as a kick in any phase, the client records the named protocol (a range's upper end, a list's highest) for that server's address (and a transfer's target) in `server_protocols.json`, and rejoins once with it ("Rejoining as 26.4 for this server…"). Later joins use it without probing; a later message overwrites it; a 60 s guard stops loops. The status ping still asks as 26.3. Tests: `net/eternal_version_hint_chat`, `net/eternal_version_hint_kick`.

- **Configuration phase desync** (`net/connection.rs` `config_sequence`): 16 frames in a row with ids the configuration table lacks (the server is in play while the client waits in configuration) disconnect with a protocol error, as vanilla does on the first, instead of hanging forever; `start_configuration` is logged on the net thread.

## The connection

- **The net thread never waits on the game thread; chunks parse off-thread** (`net/level_shape.rs`, `net/chunk_wire.rs`): the connection's event queue is one unbounded FIFO (was bounded at 256), so a main-thread freeze can't stall the net thread and its keep-alive replies. Chunk flow is paced by counting queued columns: past 256 waiting, `ChunkBatchReceived` asks for 1 chunk per tick. Chunk columns are parsed on the net thread and ride inside the same ordered `ChunkLoaded` event; the dimension's height is published with its `DimensionInfo` event, so a respawn followed by chunks parses with the new dimension. The worst main-thread drain in a 921-chunk join went from 1–2.5 ms to 0.5–0.8 ms. Movement, tick end, pong, acks, clicks, chat and teleport accepts are unchanged. The log file defaults to `info,pomme_client=debug` (`RUST_LOG` overrides), and the per-edit remesh line is `trace`.

- **Net stack** (multiplayer-safe, wire bytes identical): server-list pings have a 10 s deadline over resolve, connect, status and pong, then show "Can't connect to server". flate2 is pinned to zlib-rs. In play, outgoing packets are coalesced: the queue is drained and flushed once, never held for a timer; login, config and status still flush per packet (`RawWriter::queue`/`flush`, test `batching_leaves_the_byte_stream_unchanged`). AES-CFB8 decryption is batched through AES-NI (about 103 to 800 MB/s; `net/crypt.rs`); encryption stays serial. `--cpu-bench net_` covers frame split, chunk inflate, small deflate and CFB8. Inflate backends were compared on real chunk packets: zune-inflate and fdeflate are no faster than zlib-rs; libdeflate (C) is about 1.6x faster but saves only ~20 µs a chunk, so zlib-rs stays.

- **Packet inflation** reuses one zlib inflater per thread instead of a new
  one (and its 32 KiB window) per packet: 6% faster on a chunk-sized packet
  (`net/frame.rs`, timing test `inflate_speed`). The build already uses
  flate2's zlib-rs backend.

- **Packet Fixer equivalent** (`net/frame.rs`, `pomme-protocol` `codec.rs`, `item.rs`, `chunk.rs`): limits that kick players on big or modded servers are raised but still bounded. Frames up to 32 MiB (vanilla 2 MiB, with a 4-byte length prefix allowed), 64 MiB inflated packets (vanilla 8 MiB), NBT depth 2048 (512), a 262144-character default string limit (32767), 8 MiB chunk sections (2 MiB). What we send keeps vanilla's limits. The client has no network read timeout or NBT size accounter to raise. Tests: `pomme-protocol` (NBT 600 deep decodes, 3000 errors), net unit tests (a 10 MiB inflate, a 3 MiB frame, an oversized size still errors).

## Packets and data

- **Server packets that were ignored** (`net/misc_wire.rs`, `net/bundle.rs` `BundleAssembler`, `world/server_state.rs`, `app/phases/leash.rs`, `app/phases/server_events.rs`, `block_overlay.rs` `draw_all`, `item_model.rs` compass, `ui/chat.rs`, hooks in `core.rs` and `in_game.rs`): `bundle_delimiter` bundles are released whole in one frame, so spawned entities don't pop in with defaults; other players' block cracks (per breaker, expiring as vanilla) draw alongside ours in one batch; leashes are 24-segment ribbons with vanilla's alternating shades; `custom_chat_completions` feed chat tab completion with vanilla's matching; `player_look_at` turns the camera; `set_default_spawn_position` points compasses at the world spawn; `change_difficulty` shows in F3; `select_advancements_tab` opens that tab. `game_rule_values` and `server_data` are stored only: in 26.4 neither carries reduced debug info, immediate respawn or a secure-chat flag. Not yet: compass wobble and lodestone/recovery targets, the fence knot model, the difficulty button. Tests: `entities/eternal_bundle_armor_stand`, `world/eternal_server_state` (harness steps `break_progress`, `leash`).

- **Click hashes checked against vanilla** (`net/translate/item_hash_vanilla.rs`, `pomme-item/src/components/forms.rs`, `player/click_sync.rs`): the `HashedStack`s in `container_click` match vanilla 26.4's for ~125 GUI-style stacks (styled names and lore, custom model data, tooltip display, profiles, custom data, attribute modifiers, potions, banners, trims), computed by a Java harness on the real jar. `can_break`, `can_place_on` and `lock` had no hash form and now do. A server's slot, cursor or content update within 1.5 s of a predicted click is counted and logged ("server answered a predicted click"); scripts can `expect = { container_corrections = 0 }`. Test: `items/eternal_click_hashes`.

- **Legacy biome sky colours** (`net/legacy_biome_colors.rs`, a hook in `net/environment_wire.rs` `environment`): a pre-26 server behind a proxy (seen on Woodbreakers after the lobby moved the player there) sent 72 biomes and a dimension type with no `minecraft:visual/sky_color` or `fog_color` attributes, so the sky read the attribute default, black. When neither the dimension type nor any biome sets one of sky colour (dimensions with weather only), fog colour or water fog colour, each biome gets its legacy `effects` colour, or the pre-26 overworld sky from its temperature, fog `#C0D8FF`, water fog `#050533`. A 26.x server that sets them is never changed. The first biome's keys are logged on each dimension, for the next black-sky report. Tests: 4 unit tests (plains' old sky `#78A7FF`).
