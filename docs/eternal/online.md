# Friends, LAN, voice and Discord

The Friends screen and presence, Open to LAN for SteelMC worlds, voice chat
compatible with Simple Voice Chat (`pomme-voice`), and Discord Rich Presence.

## Friends screen

- **Friends screen** (`ui/menu/friends_screen.rs`, layout in
  `ui/menu/friends_layout.rs`): a vanilla header/footer screen instead of
  Pomme's overlay, whose tab and remove sprites 26.4 no longer ships. The
  title sits over Friends / Requests / Add Friend tabs, with the list in the
  dark panel and Refresh and Done in the footer. Friends get a search
  field, heads, a coloured status dot with what they're playing (server,
  Realms, hosted world, offline), and Remove on hover, which asks first.
  Requests show Accept / Decline or Cancel on hover. Add Friend says
  whether the request went through. Every tab has an empty state, plus
  sign-in, loading and error states with a button. In test builds,
  `option = { fake_friends = "populated" }` (or `requests`, `empty`,
  `loading`, `failed`) signs the menu in to made-up lists that never touch
  the network. Test: `ui/eternal_friends`.

## Friends and Open to LAN

- **Friends and Open to LAN** (`ui/menu/friends_screen.rs`, `ui/menu/presence.rs`, `online.rs`, `app/online_host.rs`, `pomme-singleplayer/src/lan.rs`; hooks in `ui/pause.rs`, `app/mod.rs`, `app/phases/in_game.rs`, `app/input/mod.rs`, `ui/menu/servers.rs`): the pause menu has Friends and Open to LAN / Close to LAN. Opening serves the SteelMC world over TCP (up to 8 players) and announces it with vanilla's LAN beacon (UDP multicast 224.0.2.60:4445, `[MOTD]…[/MOTD][AD]port[/AD]`). The Friends key (`key.friends`) is unbound by default because O is the shader pack selection key. Online Options > Visibility (Hidden, Limited, Full; default Full) replaces the two old switches and decides what our presence post says (Online, Online (World), Online (Server), Online (LAN), Online (Realm)), as vanilla 26.4 does. Opening to LAN prints an invite code `EC-XXXX-XXXX-XXXX` (the host's LAN IPv4 and port plus a check byte) that Direct Connection accepts in place of an address. What 26.4 actually has: presence is only a status word POSTed to `/presence`, and the only push channel (authlib's signalling WebSocket) delivers presence and friend-list updates; `MultiplayerScope` is OFF or LAN, and the online hosting, Invite and Ask to join strings in the lang file are used by no code. So friend invites, Ask to join, an Online scope, UPnP and listing LAN worlds in Multiplayer are not built. **Guest login:** the server config stays offline (the host's own connection is the in-process pipe), but each TCP guest carries a per-connection `GuestLogin` (SteelMC patch `steel-login/src/eternal_guest.rs`, hooks marked `// Eternal:` in `handlers/login.rs`). With a signed-in host, guests get the encrypted handshake and the session server's `hasJoined` (kicked with vanilla's "unverified username" message if it refuses); with an offline host they are admitted unverified, and the opening chat line says guests are not verified. In both modes a guest whose name (case-insensitive) or UUID matches a connected player, the host included, is kicked ("name taken"); the host's UUID is the offline UUID of its name, so the same account on another PC is refused by name. `ETERNAL_SESSION_SERVER` points `hasJoined` at a mock (default Mojang's). Not done: compression for guests (SteelMC pre-encodes broadcast and chunk packets with the server's single threshold, so guests stay uncompressed). Tests: `online/open_to_lan`, `online/visibility_option`, `ui/eternal_friends`, unit tests for presence, invite codes and the beacon.

## Sharing a world with friends (2026-12-16)

Eternal Friends' world sharing through `eternal-relay` (the owner's
`FRIENDS_PLAN.md` phase 4), for worlds on their own server (Fabric, Paper,
Pumpkin); a SteelMC world keeps Open to LAN.

- **Host:** the pause menu's Share to Friends (in Open to LAN's place,
  `ui/pause.rs` `HostButton`) asks the friends server for a room
  (`CreateRelayRoom`, friends only, 7 guests). Its answer names a relay and
  a host ticket; `friends/relay_bridge.rs` `host` keeps one connection to
  the relay and opens a loopback connection to the world's server
  (`LocalWorld::port`) for each guest stream (`OPEN` / `DATA` / `CLOSE`
  frames, a `PING` every 15 s). Our presence becomes `HostedWorld` with
  the guest count (`eternal::push_presence`). Stop Sharing, leaving the
  world or the relay dropping ends it, with a chat line.
- **Guest:** a friend sharing a world shows `Sharing "World" (n/8)` on the
  Friends screen and a Join button (play icon); we share, online friends get
  Invite (envelope). Join asks for a guest ticket (`RequestRelayJoin`),
  binds a loopback port and the menu connects to it like any server. The
  relay takes each ticket once, so every connection the game makes there
  (the version probe, the login) asks for a fresh one
  (`relay_bridge::TicketSource`). Joining from inside a world says to
  leave it first.
- **Security:** a signed-in host's server runs in online mode, so guests
  sign in with Mojang and the stream is encrypted end to end; the relay
  sees only ciphertext, and neither side sees the other's address.
- **Invites** (`InviteReceived`) become a chat line in a world or the
  Friends screen's message line, and are kept until they expire
  (`sharing::invites`).
- **Code:** `eternal-client-core/src/friends/{sharing,relay_bridge}.rs`,
  `app/online_host.rs`, `app/phases/in_menu.rs` (the join's connection).
- **Tests:** unit tests run two guests through a stand-in relay to a server
  and back, a refused hello, row actions, invites.
  `eternal-client-core/examples/relay_e2e.rs` plays the friends server's
  part against a real `eternal-relay` (see its header); with it a headless
  game joined a Fabric server through the relay.

## Per-server settings (2026-12-16)

`ui/server_presets.rs`, Settings > General > Per-Server Settings (on by
default). Each server remembers the shader pack, render distance and distant
terrain changed while on it; joining puts them back and leaving restores
the usual ones. A server gets a preset only once one of the three is
changed there, so a change made on the title screen still reaches every
server without one. While on a server with a preset, the options file keeps
the usual values. Saved in `eternal_server_presets.json`; the test runner
deletes it between scripts. Unit tests in the module.

## Server list pre-ping (2026-12-16)

A second after the title screen first appears, the first 12 saved servers
are pinged, so Multiplayer opens with their status in. Not at boot, and
once a launch; F5 in the list still refreshes.

## Voice chat

- **Voice chat, compatible with Simple Voice Chat** (crate `pomme-voice` for the protocol, Opus and the relay core; client `voice/`, `audio/voice_capture.rs`, `audio/voice_out.rs`, `net/voice_wire.rs`, Settings' Voice Chat tab `ui/menu/options/video_settings/voice_tab.rs`; host `pomme-singleplayer/src/voice_host.rs` and SteelMC `steel-core/src/eternal_voice.rs`). Speaks SVC compatibility versions 21 (SVC 2.7, 26.4 builds from late 2026) and 20 (SVC 2.6.28): it asks for 21 first, and when the server answers with SVC's "incompatible version" line (hidden) or nothing within 4 s, asks again with 20. Version 21 adds a connection id to the secret, a nonce in the authentication ack that the client echoes in a connection check (resent each second until acknowledged), and `voicechat:client_state` (muted, disabled) in place of `update_state`. Audio is decoded and played per SVC channel id, so add-ons playing several streams for one sender (music, AudioPlayer) don't share a decoder. An empty `voice_host` uses the address the game connection reached (after SRV), and a bare port is a port on it. A proxy moving the player to another server (configuration phase) restarts the handshake. Groups and audio categories the server announces are tracked (`join_group`, `leave_group`, `create_group`); there is no group screen yet. **Plasmo Voice 2.x** is spoken too (`pomme-voice/src/plasmo/`, client `voice/plasmo.rs`): the client registers `plasmo:voice/v2`, answers the server's player-info request with a 2048-bit RSA public key (made on a thread, so the request is answered on a later frame; Plasmo repeats it until then), takes the UDP address and secret from Connection (`0.0.0.0` means the game's address), unwraps the AES key from Config (PKCS#1 v1.5), and talks through the `proximity` activation at its default distance. UDP datagrams carry Plasmo's 29-byte header; only the Opus frame is encrypted (AES/CBC/PKCS5, fresh IV per frame). Source audio is placed by its SourceInfo (player, entity, static point, or at the listener), an unknown source is asked about once, end of speech goes over the game connection, and mute/deafen are sent as player state. SVC wins when a server offers both. Not done: a distance picker (Plasmo's 8/16/32), stereo, and other activations (Plasmo add-ons' groups and broadcast). Before that: the `voicechat:*` plugin-channel handshake (secret request and response), then UDP to the voice server, AES-128-GCM with a 12-byte IV, with authentication, keepalive, Mic and PlayerSound packets, an end-of-speech packet and player-state messages. Written from the protocol's packet layouts, without SVC's code. Opus is `libopus_sys` with `bundled` + `static` (builds libopus with CMake on Linux and Windows; `audiopus_sys` and `opus-static-sys` install to `lib64` on Fedora and fail to link). Capture and playback go through OpenAL (capture device, sources at the speaking player for proximity, per-speaker volume, gap concealment). Push to talk (Caps Lock, as in SVC) is the default activation; voice activation with a threshold is an option. M mutes the mic, N turns voice chat off, Whisper is unbound. A HUD icon shows talking, muted or deafened, and a speaker mark is drawn over speaking players. The Voice Chat tab has activation, threshold, input and output device, mic and output volume, a level meter, a mic test (loopback), mute and deafen. On a server without SVC nothing happens. The integrated server hosts an SVC-compatible voice server on a system-chosen UDP port, relaying by distance within a dimension, so LAN guests can talk; `CRawCustomPayload` was added to SteelMC because its `CCustomPayload` length-prefixes plugin payloads. Not done: groups, per-player volume UI, output device changes before restart, the host's voice-state broadcast, and a test against a real SVC server (the harness runs one client; audio between players is covered by an integration test with three protocol clients against the relay core). Tests: `cargo test -p pomme-voice` (17), client `voice` unit tests, `voice/voice_singleplayer` (fake mic, silent).

## Discord Rich Presence (2026-12-16)

`eternal-client-core/src/discord.rs`. A worker thread connects to Discord
and sends updates, so a slow Discord never stalls the game; with Discord
closed it retries every 20 s. Discord shows the application's name and
logo as the title, then "Playing Minecraft <version>" and "In the menus" /
"Singleplayer: <world>" / "Multiplayer: <server>" (a bare IP never shows),
with the time in it. Settings > Discord turns it off or hides each piece,
at once (`DiscordOptions`, saved as `discord` in options.json).
`AppCore::tick_discord` syncs options and state each frame and starts the
worker the first time it's enabled. It needs the "Eternal Client" Discord
application's id in `APP_ID` (or `ETERNAL_DISCORD_APP_ID`) and an art
asset named `logo` (`tools/windows/eternal-icon.png`); until then it stays
off and Discord's own game detection shows the process name.

## Encrypted chats (2026-12-16)

Direct and group messages are end-to-end encrypted
(`eternal-friends-proto/src/e2ee.rs`, feature `e2ee`, which only the client
turns on): X25519 identity keys, HKDF-SHA256, AES-256-GCM; a group message
is encrypted once and its key wrapped for each member, so someone who left
can't read later ones. Each install keeps its private key in
`friends-e2ee/<uuid>.key` and publishes the public half; the friends server
stores and relays only public keys and ciphertext, and refuses plain text.

Reviewed before shipping (`friends/chat.rs`):
- Decrypted text is cleaned like what we send (`shown`): the server can't
  strip `§` codes or control characters from ciphertext any more.
- The server hands out the keys, so a friend's first key is pinned
  (`<uuid>.pins`) and a different one later shows a warning in the
  conversation and in chat (`learn_key`); the server can't replace our own.
- A message that doesn't decrypt says so; one waiting for a key waits (at
  most 2000); one from before encryption is marked "(not encrypted)".
- Not covered: forward secrecy (long-lived keys), the server re-sending an
  old message, and a second PC (a new key: messages to the old one stay
  unreadable there).

## Switching the friends service (2026-12-16)

Settings > Friends (under Client) cycles Eternal Friends, Microsoft and Off,
live: the old service's lists and chats are cleared, Eternal Friends'
connection stops when leaving it (`friends::provider_for`), and the new
service loads at once (`apply_friends_service_click`). Test:
`ui/friends_service_setting`.

## Telemetry (2026-12-16)

Opt-in reports to the developers (`eternal-client-services/src/telemetry.rs`),
**off by default**. The first start asks once (`ui/menu/telemetry_consent.rs`,
after the crash screen if there is one): three parts, each OFF until the
player turns it on, then Done. Settings > Telemetry (under Client) changes
them later and can make a new anonymous id. Players who had the client
before see the question once too.

- **Crash Reports:** the reports `crash_report` writes, sent at the next
  start (last 14 days, each once; `crash-reports/.telemetry-sent`), at most
  256 KiB, with the home folder replaced by `~` and the profile and OS user
  names by `<player>` (`telemetry::scrub`).
- **Performance Stats:** per world session (`app/telemetry_hooks.rs`, on
  leaving a world or closing in one): minutes, frames, average fps, 1% low
  fps (a lock-free 4-fps histogram fed each in-world frame), the game's
  memory, resolution, render distance, shader pack on/off, distant terrain
  on/off, singleplayer or multiplayer.
- **Hardware Info:** once per start: OS release, CPU and threads, RAM, GPU,
  vendor, Vulkan version, VRAM, display size and refresh rate.
- **Never sent:** the account, its UUID or name, server addresses or names,
  world names, chat, IPs. Reports carry a random install id
  (`telemetry-id` in the game directory).

**Wire:** `POST https://telemetry.eterneon.net/v1/events`, JSON
`Envelope { schema: 1, install_id, client_version, build ("release" |
"debug"), os, arch, kind ("crash" | "performance" | "hardware"), sent_at
(Unix s), data }`. `data` for `crash` is `{ file, summary, report }`; for
the others the `Performance` / `Hardware` structs. Any 2xx counts as
received (a crash report is marked sent only then). Sending runs on its own
thread with a 15 s timeout and never blocks the game.
`ETERNAL_TELEMETRY_URL` overrides the URL; unit tests and test-harness
builds send nothing without it, and skip the first-start question.

Tests: `telemetry` unit tests (options default off, scrubbing, the
histogram's average and 1% low, a real POST of an envelope to a local
listener), the consent screen's row flips.

## Networking speed-ups (2026-12-16)

- **Outbound packets** (`eternal-net-client/src/net/frame.rs`): framed
  straight into the writer's buffer (`pack_into`), compressed by one reused
  zlib state per thread at level 4 (about twice as fast as 6, near the same
  size). The compressor resumes mid-input when its first buffer is too
  small (test: a 1 MiB random packet).
- **Connecting** (`resolve.rs`): IPv4 and IPv6 candidates interleaved
  (RFC 8305), attempts staggered 150 ms, sockets with `TCP_NODELAY`,
  keepalive and 256 KiB buffers.
- **Relay bridge** (`friends/relay_bridge.rs`): frames sliced from one read
  buffer without copies, up to 32 frames / 128 KiB per write, 64 KiB copy
  buffers for guests, tuned sockets. Checked live with
  `examples/relay_e2e.rs`.
- **Open to LAN / shared worlds** (`pomme-singleplayer/src/lan.rs`, SteelMC
  `steel-login`, `steel-protocol`): a dual-stack listener (IPv6 and IPv4),
  and TCP guests negotiate vanilla compression (threshold 256) while the
  host's in-process pipe stays uncompressed; broadcast packets are
  re-framed per guest.
- **Direct connections** (`friends/p2p.rs`): groundwork, not wired:
  finding this host's global IPv6 and LAN address, STUN, NAT mapping and
  UDP hole punching, plus `relay_bridge::connect_direct_or_relay`. Using it
  needs the friends server to pass these addresses between friends.
