# User interface

Menus, Settings, Key Binds, the HUD and F3, chat, tooltips, container and
book screens. Most of it lives in `eternal-client-core` (`ui/`, `ui/menu/`);
paths below are relative to its `src/` unless they name a crate. Plugins'
edits to the UI are in [plugins.md](plugins.md); Friends and voice in
[online.md](online.md); the resource pack screen and Modrinth browser in
[resources.md](resources.md).

## Menus and theme

The menus otherwise use the **Java** theme, vanilla's look. The Eternal theme
(a GPUI title screen and menus) has been removed; a saved setting that picked
it now opens the Java theme. The paintbrush button on the title screen still
switches to Pomme's own Pomme and Bedrock themes. There is no narrator.

- **Trimmed menus**: the title screen has no Minecraft Realms button (the
  buttons below move up), and its Friends, Language and Accessibility icons
  sit in a row under Options... and Quit Game; Options has no Telemetry
  Data or Pomme Settings (Font Settings is at the top of Language's list); the pause menu has no Give Feedback or Report Bugs, and
  Options takes its whole row.

- **Centered pause menu** (`ui/pause.rs` `centered_grid_y`): the Esc
  menu's buttons, and those of its Benchmark screens, sit in the middle of
  the screen with the title above them, where vanilla puts them a quarter
  of the way down.

- **UI animations** (`ui/anim.rs`): button highlights fade in (80 ms) and
  out (160 ms); the mouse wheel glides the server, world, friends and
  options lists over about 120 ms instead of jumping; and a menu screen
  fades in over 130 ms as it opens, its backdrop excepted so going between
  menus doesn't flicker. Inventories and other containers still open at
  once.

- **Developer tools**: the pause menu's Benchmark (FPS / frametime, chunk
  loader) only shows with `"dev_tools": true` in the profile's
  `options.json` (`~/.local/share/eternal-client/profiles/default/` on
  Linux). It is off by default and has no button.

- **Crash reports** (`crash_report.rs`): a crash writes
  `crash-reports/crash-<time>-client.txt` in the game folder (version,
  system, the panic and where it happened, and the last lines of the log).
  The next launch opens on a screen saying so, with Copy Report, Open
  Folder and Continue (`ui/menu/crashed.rs`).

## Settings

- **Settings, Sodium-style** (`ui/menu/options/video_settings.rs`; Video
  Settings until 2026-12-13): categories down the left side
  (`video_settings/sidebar.rs`, since 2026-12-15; tabs across the top
  before), in groups (Video: General, Quality, Performance, Shaders; Game:
  Controls, Chat, Accessibility, Voice Chat; Client: Plugins, Profiles,
  Updates) and Experimental apart at the bottom. Each category has one of
  vanilla's formatting colours, a strip beside its name, its name in that
  colour while open, and the open category's name over its options;
  Experimental is always red. Experimental holds Generate Distant Terrain.
  Each option a dark row with its name on the left and its value on the
  right, in groups, and the hovered option's description and performance
  impact in a panel beside it. Sliders show their track when hovered.
  Pomme Settings is gone: its Performance, Shaders and Updates pages are
  the last three tabs. Every row runs the handlers the old grid did, so
  saving and effects are unchanged. Tests: `ui/pomme_settings` (every tab),
  `ui/chunk_detail`, `ui/chunk_fade`, `ui/inactivity_fps_limit`.
  - Controls (with Mouse Settings), Chat Settings, Accessibility Settings
    and Plugins (with Zoom's settings) were screens of their own and are
    now tabs, their rows in headed groups
    (`video_settings/settings_tabs.rs`). Options inert in vanilla's
    screens here (High Contrast, Glint Speed, Raw Input and the like) are
    left out, and Accessibility's copies of chat options live only on the
    Chat tab. Anything that opened one of those screens (chat's settings
    link, the title screen's Accessibility icon) opens Settings on its
    tab, and Done returns where Settings was opened from.
  - Options is shorter: Settings... beside Key Binds..., Resource Packs...
    beside Language..., then Credits & Attribution. Key Binds returns to
    whichever screen opened it. Tests: `ui/controls_options`,
    `ui/options_scrollbar`, `player/zoom`, `player/auto_jump`.
  - A slider's track shrinks beside a long name and value ("Max
    Framerate", "Menu Background Blur"), so they never overlap.

- **Settings > Zoom** and **Settings > Plugins**: see [Zoom](gameplay.md#zoom)
  and [Plugins](plugins.md).

- **Long option values** (`ui/menu/options/video_settings.rs`): a value too long for its row (a shader pack's file name) drops `.zip` and is cut with an ellipsis instead of drawing over the option's name.

- **Settings profiles** (Video Settings > Profiles, `ui/menu/profiles.rs`):
  PvP, Building and Custom. Save Profile keeps the current view, camera,
  framerate and quality options as that profile; Load Profile puts them
  back. PvP and Building start with presets of their own. They are kept in
  `settings_profiles/` in the game folder.

- **Vanilla options import** (`ui/menu/import_vanilla.rs`): the first
  launch, with no `options.json` yet, takes vanilla's `options.txt` (one in
  the game folder, else the vanilla launcher's `.minecraft`): field of view,
  distances, GUI scale, brightness, sensitivity, framerate, quality options,
  sound volumes, language and key binds.

### Settings search (Options)

- A search box at the top of Options (left of the title) filters every option of every
  settings screen: Video Settings (General, Quality, Performance, Shaders, Updates, Profiles),
  Controls, Chat, Accessibility, Plugins and Voice Chat (the Settings tabs), plus Options'
  own FOV, Music & Sounds, Skin Customization, Online, Mouse and Font Settings. Language and
  Resource Packs are lists, not options, so they show as buttons that open those screens.
- Matches are the real, working controls in one scrollable list, each under a small grey line
  naming its screen ("Video > Performance"). A word matches the option's name, its screen or
  its description, any case; several words all have to match. A click flips or cycles the
  option, a drag on a slider's track moves it, and the hover tooltip carries the description,
  all through the handlers the option's own screen uses (`apply_option_click`,
  `apply_slider`, and the Plugins/Voice handlers), so nothing is per-option. Options inert in
  this client (disabled on their own screen) are left out of the grid screens' results.
- Clearing the box (its cross, or Esc) brings the normal Options screen back. Leaving Options
  empties the search.
- How: Video Settings' tabs already build their options as rows (`video_groups`); the
  vanilla-style grid screens are read by a capture hook in `build_options_grid` (the
  screen's builder hands over its rows instead of drawing). This is the real-controls
  version, not the navigate-and-highlight fallback.
- Code: `ui/menu/options/video_settings/settings_search.rs` (collection, filter, results
  screen, unit tests); hooks marked `// Eternal:` in `ui/menu/options.rs`, `mod.rs`,
  `servers.rs` (the text field target) and `video_settings.rs`. In-game test:
  `ui/settings_search`.

## Key Binds

- **Key Binds search**: Key Binds opens with its search box focused. Typing
  keeps the binds whose name, category or key holds every word typed
  ("zoom", "inventory", "left shift").

- **Key Binds search and shader keys** (`ui/menu/keybind_filter.rs`, `ui/menu/shader_keys.rs`, `app/phases/shader_keys.rs`, `renderer/pack_status.rs`, small `// Eternal:` hooks in `catalog.rs`, `options.rs`, `ui/menu/mod.rs`, `renderer/mod.rs`, `in_game.rs`): a search field under the Key Binds title filters live by binding or key name (case-insensitive; headers only with a match; the header is 22 px taller than vanilla). A "Shaders" category, as Iris has: R reloads the pack from disk ("[Shaders] Reloaded shaders" or the compile error in chat), K toggles shaders keeping the pack selected, O opens Video Settings on the Shaders tab; active only with no screen or text field open. Tests: `ui/eternal_keybind_search`, `world/eternal_shader_keys`, 5 filter unit tests.

## Multiplayer screens and accounts

- **Server list details**: each server shows its ping in milliseconds by
  the player count, and a server on another version shows which one it
  needs.

- **Server list Refresh freeze**: the Refresh button took the ping results' write lock while the list still held their read lock, so the game waited on itself; the refresh now runs after the guard drops (`ui/menu/servers.rs`). Test: `ui/eternal_server_list_refresh`.

- **Reconnect** (`ui/menu/reconnect.rs`): losing a multiplayer connection
  counts down five seconds and joins the same server again, at most three
  times in a row; Cancel stops the count. A join that failed only offers
  Reconnect. Test: `ui/eternal_reconnect`.

- **Account switcher**: the account screen lists the other signed-in
  accounts as "Switch to ..." buttons, and Add Account signs in another.

### Multiplayer search and pinned servers

- A search box under the title of Play Multiplayer (same look and size as Select World's)
  filters the list live by name or address, any case. Rows map back to the real list, so
  Join, Edit, Delete, Pin and the move arrows act on the server you see. A selection the
  filter hides is dropped. Each visit from the title or main menu starts with an empty
  search; Add, Edit, Delete and Direct Connection keep it.
- Pin / Unpin sits in the second button row (five buttons now, spanning the width of the
  row above). Pinned servers sit at the top in pin order (a pin goes to the end of the
  pinned group) and show a small gold tack after the name. The hover move-up/down arrows
  work inside a group: pinned servers reorder their pins, the others swap in the list, so
  pinned stay on top.
- Pins are stored in `eternal_server_pins.json` in the game dir (`[{name, address}]`),
  never in the server list file, so vanilla and other launchers read that file unchanged.
  Editing a server keeps its pin; deleting it drops the pin.
- Code: `ui/server_pins.rs` (pins, filter and ordering, unit tests); hooks in
  `ui/menu/servers.rs` and `ui/menu/mod.rs` marked `// Eternal:`. In-game test:
  `ui/server_list_search`.

## HUD and F3

- **Hotbar Height (as the Raised mod)** (`ui/raised.rs`, read by `hud.rs`, `chat.rs`, `spectator_menu.rs`; a slider in Video Settings beside Attack Indicator, 0–40 GUI px, default 0): lifts the hotbar and everything tied to it together: hearts, armour, food, air, mount hearts, XP/jump bar and level, held item name, action bar, offhand slot, hotbar attack indicator, the spectator bar and the chat history (the chat input stays at the bottom); touch selection follows. Autosave notice and subtitles stay put, as in vanilla. Test: `ui/hotbar_height`.

- **F3 shows cards** (`ui/eternal_debug.rs`), in place of vanilla's text
  columns:
  - top left, where you are: position, block, chunk, facing, the block
    you're looking at and its state, chunks loaded and drawn, the CPU and the
    window size;
  - a second column left of the right one, when the window is at least
    620 GUI pixels wide (2026-12-16): **GPU passes** (the frame's GPU time,
    then its six slowest passes, averaged over half a second, a pass taking
    a quarter of the frame in yellow) and **video memory** (the six largest
    allocations by name, read once a second), so a shader or server pack's
    cost shows without a profiler;
  - down the right, one card each, its accent on its right edge, for the GPU (name, vendor, Vulkan version,
    VRAM used of the driver's budget), memory (the game's own and the
    system's, with a bar), frame rate (now, the last minute's average,
    lowest and highest, the 1% low and a graph of the minute), and the
    network (singleplayer, or the server and your ping);
  - bottom right, under those, the entities loaded: the total, a bar split by hostile,
    passive, items, players and other, and a legend in rows beneath it.
  Memory and the CPU's name are read from `/proc` on Linux (other systems
  show "unknown"). Debug entries switched on in Debug Options still show
  while F3 is closed. Boss bars and the scoreboard sidebar hide while F3 is
  open (`hud.rs`, `debug_screen`), where vanilla draws them under its text.
  Test: `ui/debug_cards`.

- **F3+B hitboxes and Targeted Entity** (`entity/hitbox_debug.rs`, `DebugHitboxes` action, small `// Eternal:` hooks in `in_game.rs`, `renderer/mod.rs`, `chunk_borders.rs`, `eternal_debug.rs`, `catalog.rs`, `non_living.rs`): F3+B toggles vanilla's `EntityHitboxDebugRenderer` lines (white box, position point, red eye slice for living entities, blue 2-block view line, ender dragon parts, painting and item frame boxes) within 96 blocks, with "Hitboxes: shown/hidden" in chat; the F3 card shows the targeted entity's position and registry id. Unlike vanilla, invisible armor stands, display entities and area effect clouds get lines too, so a server's holograms can be told apart; other invisible entities (players, mobs) stay hidden as in vanilla. Not yet: vehicle passenger boxes, item entities, the local player in third person. Test: `ui/eternal_hitboxes`.

## Chat

- **Chat extras** (`ui/chat_extras.rs`): a repeated line stacks into one
  with `(x3)` after it; lines can show the time they came; a player's line
  gets their face; right-clicking a line with chat open copies it;
  Ctrl+F searches the chat; the chat and what you sent outlive a
  reconnect. When you die, a line in chat gives where ("You died at X, Y,
  Z in the Overworld"). Test: `ui/eternal_chat`.

- **Chat mentions** (`ui/chat_mention.rs`): a chat line that names you
  (case-insensitive, whole word: "@steve," matches Steve, "Steven" doesn't)
  gets a soft gold tint behind it, in the open chat and the fading HUD
  chat, and plays a quiet `entity.experience_orb.pickup` ping at 25%
  volume, at most once a second. Never for lines you sent (the sender for
  player chat, the `<name>` prefix for system echoes), lines the client
  wrote, action-bar messages, or anything in the first three seconds after
  joining (a server's chat history replay: tinted, silent). Chat Settings
  has Mention Highlight and Mention Sound toggles (on by default). Extra
  keywords are supported by the matcher but have no options field yet:
  `ChatOptions` is `Copy` and Options has no text-field row. Test:
  `ui/chat_mention`.

- **Chat separator on server change** (`net/server_separator.rs`; hooks in `app/mod.rs` `start_connecting`, `app/core.rs` and `net/config_wire.rs`, which now reads the `minecraft:brand` payload): every join to a server other than the last one (the first of a launch and singleplayer included) adds a grey local line `──── Name (address) ────` to chat, the saved-list name if there is one, and the same line to `latest.log`. A proxy moving you to another backend (the brand changing, e.g. `Velocity (...) → Paper`) adds one too; world changes within a backend and reconnects to the same server don't. The line is a local message, never signed or reportable. Chat history now also survives a transfer (`ChatState::adopt_late_history`: the new game was built before the old one dropped). Tests: unit tests, `net/eternal_server_separator`, `net/eternal_transfer`.

- **Social Interactions** (`ui/social.rs`, `ui/menu/social_screen.rs`):
  vanilla's screen, opened in game with P (`key.socialInteractions`, in
  Controls > Multiplayer; nothing else uses P). Tabs All (listed players
  from the tab list, you included but without a button), Hidden and
  Blocked, a search box (case-insensitive, focused on open), and per row
  the face, name and a Hide / Show button. A hidden player's player chat
  is dropped client-side (`hides_message`, hooked in `app/core.rs`'s
  `ChatMessage` handler beside the plugin hide); your own lines never are.
  The hidden list lives in memory for the whole run, a disconnect keeps it,
  as vanilla's `PlayerSocialManager` does, and a hidden player who left
  stays under Hidden by the name they had. Left out on purpose: Report
  (needs Mojang's services) and the Microsoft block list, so Blocked is
  always empty ("No blocked players in chat", "Manage with Microsoft
  account"); no account API is called. Servers that chat through system
  messages (Hypixel's lobbies) carry no sender UUID, so nothing hides
  there, as in vanilla. The harness has no second client, so the test uses
  `option = { fake_social_players = 3 }` for made-up rows. Test:
  `ui/social_interactions`.

## Language and text

- **Language** (Options > Language...): every language the game's assets
  carry, by name and region (`lang_names.rs`). Choosing one reloads the
  text and tells the server, as vanilla does (`ui/menu/options/language.rs`).

- **Right-to-left text** (2026-12-16, `eternal-text/src/bidi.rs`): Hebrew,
  Arabic and Persian draw as vanilla's `getVisualOrder` gives them: Arabic
  letters joined into their presentation forms (lam-alef ligatures too),
  then each line reordered by the Unicode bidirectional algorithm, its
  direction from its first strong character, brackets mirrored. Applied in
  `font_spans`, which every text draw goes through; text with no
  right-to-left character only pays for the check.

## Tooltips: scrolling and shulker box contents

An item's attribute lines include the modifiers its enchantments add
(Efficiency's mining speed, Depth Strider's water movement, Sweeping Edge),
worked out from the server's enchantment registry like vanilla
`EnchantmentHelper.forEachModifier` (`item_codec::enchantment_attribute_modifiers`).

- A tooltip taller than the screen (a book, a heavily enchanted or modded item, long
  lore) scrolls with the mouse wheel while you hover it, two lines a notch. Shift + wheel
  scrolls one wider than the screen sideways. The wheel is only taken while the tooltip
  on screen actually overflows, so every other tooltip, the container and the hotbar
  behave as before. Hovering another item starts at the top again. The scroll is clamped
  to the tooltip's ends, so it can't leave the screen, and a tooltip that fits is laid
  out exactly as vanilla does.
- Hovering a shulker box (any colour) that carries the `container` component draws its
  contents above its name's remaining lines as a 9x3 grid of item icons with counts, in
  the vanilla tooltip frame. The grid sits on a faint panel in the box's colour. An empty
  box, or one whose `tooltip_display` hides `container`, shows the plain tooltip. The
  grid replaces vanilla's list of the first few item names ("... and N more"), which it
  makes redundant; any other lines (lore, durability) stay below it. Display only: the
  server's own component data is shown as sent, so it works on Hypixel and other servers.
- Code: `ui/tooltip_scroll.rs` (scroll state, wheel hook and tests), `ui/shulker.rs`
  (tint table, slot padding, element), `pomme-item` `ContainerContents` component;
  `scrolled_tooltip_box` and `push_shulker_tooltip` in `menu_overlay.rs`. Hooks marked
  `// Eternal:` in `app/input/mod.rs` (wheel), `ui/common.rs`, `ui/creative_inventory.rs`
  and `renderer/mod.rs`. In-game tests: `items/shulker_preview`, `items/tooltip_scroll`.

## Server dialogs

Vanilla 1.21.6+ dialogs (`ui/server_dialog.rs`, `DialogScreen`), opened by
`/dialog` or the server. Item widgets draw the stack itself (its model,
durability bar and cooldown) when its components read without the server's
registries. Footer and list buttons whose label is wider than the button
scroll it to and fro, clipped (`extractScrollingStringOverContents`). The
warning button opens vanilla's note about custom screens (`WarningScreen`),
whose Disconnect leaves the server with "Custom screen rejected" and whose
Back (or Escape) returns to the dialog. A `suggest_command` click puts its
text into the chat under the dialog, if chat was open, then applies the
dialog's after-action. Tests: `ui/dialog_inputs`, `ui/dialog_extras`.

## Advancements and statistics

- **Advancements**, in the style of the Better Advancements mod
  (`ui/progress.rs`): a full-screen window with a tab per tree, each tab
  showing how much of it is done. Drag or scroll to look around. Lines
  between advancements turn white once the one they lead to is done.
  Hovering one shows its description, its progress, and which of its
  criteria are met (green) or still to do (red). Test: `ui/eternal_progress`.

- **Statistics** (`ui/stats_layout.rs`), vanilla's look with more order:
  vanilla's tab bar (General, Blocks, Items, Mobs) over the dark menu
  backdrop. General opens on a summary: play time (as "12h 34m"), time
  since last death, deaths, total distance travelled, mob and player kills,
  damage dealt and taken, blocks mined and placed, items crafted and jumps,
  each with an item icon. Below it, every general statistic sits in
  sections (Time, Movement, Combat, Containers, Workstations, Interactions,
  Other), two columns on a wide screen. Blocks, Items and Mobs are tables
  with icons and vanilla's column headers; click a header to sort by it
  (most first, least first, then by name again). Counts shorten ("1.2M")
  when the screen is narrow, and long names are cut with their full text
  on hover. Every list scrolls with the wheel or its scrollbar; the wheel
  now reaches Advancements too. Test: `ui/eternal_progress`; layout checks
  `nothing_overlaps_or_runs_off_at_any_size`.

## Container and book screens

- **Beacon, grindstone, loom, cartography and mount screens** (`ui/workstation.rs`, `ui/mount.rs`, `player/menu_click.rs` `ContainerKind`s, pomme-protocol `GamePacket::SetBeacon` and `ContainerPacket::MountScreenOpen`, hooks in `in_game.rs`, `core.rs`, `net/handler.rs`): beacon power buttons for levels 1–4 with the secondary upgrade, payment slot and `set_beacon`; grindstone with vanilla's error mark; loom with the scrolled pattern grid (vanilla's `no_item_required` list or the pattern item's), `container_button_click` selection and flat dyed-banner previews; cartography table with the scaled, duplicated and locked frames (no map pixels: the client keeps no map data there); the horse, donkey, mule, llama, camel and nautilus inventory from `mount_screen_open` with saddle, armour and chest slots and the mount's portrait. Plain clicks are predicted; shift-clicks on beacon, loom, cartography and mount wait for the server. Tests: `blocks/eternal_{grindstone,loom,cartography,beacon,mount_inventory}` (vanilla server).

- **Books, lectern and code of conduct** (`ui/book.rs`, `ui/code_of_conduct.rs`, `app/phases/book.rs`, pomme-item `components/books.rs`, pomme-protocol `GamePacket::EditBook` and the `code_of_conduct`/`accept_code_of_conduct` config packets, `// Eternal:` hooks in the net, input and screen files): `open_book` opens the written book view (page counter, page buttons and keys, click events `run_command` with vanilla's confirm for permission commands, `change_page`, `open_url` through the link prompt, `copy_to_clipboard`, hover tooltips); a book and quill opens the editor (1024 characters and 14 lines a page, 100 pages, signing with a 15-character title) and sends `edit_book`; the lectern shows the book with Done and Take Book, its page synced through container data and buttons; the code of conduct prompt (Acknowledge/Disconnect, "don't show again") remembers the text's Java `hashCode` per server in `servers.json` (`acceptedCodeOfConduct`). The code of conduct has unit tests only. Tests: `ui/book_view`, `ui/book_edit`, `ui/lectern` (vanilla server).

- **Book screens (as the Scholar mod)** (`ui/book_extras.rs`, `ui/book_spread.rs`, `ui/book_format.rs`, `ui/book_files.rs`, a reworked `ui/book.rs`, hooks in `app/phases/book.rs`, `ui/text_edit.rs`, `world/block/model.rs`):
  - **Two-page spread** for the book and quill, written books and lecterns (the left page is vanilla's book sprite mirrored); turns move two pages, and a lectern turn sends `100 + page` as vanilla's `change_page` link does.
  - **Selection and formatting:** shift+arrows, mouse drag, double-click a word, Ctrl+A, copy/cut/paste (copying strips `§` codes). A toolbar over the selection has bold, italic, underline, strikethrough, obfuscated, reset and the 16 colours (also Ctrl+B/I/U), written as vanilla `§` codes. The codes count toward the 1024 per page, and an edit that doesn't fit is refused with a note. The caret never rests inside a code. Pages with bold wrap a little early so bold text stays on the page.
  - **Signing screen** on the spread: a title box, "by <author>" and a live preview. The author is the server's; no custom author.
  - **Import/export:** Export (with a "Formatting: On/Off" toggle) writes `books/book-<time>.txt`; Import picks from an in-game list of those files and is undoable; imported text splits by word to fit 1024 characters, 14 lines and 100 pages. Viewers can export too.
  - **Dyed books:** a `book`, `writable_book`, `written_book` or `enchanted_book` with `dyed_color` is tinted in the hotbar, inventory and hand (the whole sprite, not only the cover).
  - **Earlier extras:** undo/redo (Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z), PageUp/PageDown, Alt+Home/End, Insert/Delete Page, click to place the caret, an `n/1024` counter; Home/End and Ctrl+F search (text or page number) in written books and lecterns.
  - Server packets are vanilla's throughout.
  - **Reading pose** (`renderer/pipelines/entity_renderer/book_pose.rs`, hook in `compute_anim`): a player holding a written book or book and quill in the main hand raises it in front of the chest, only when not mid-swing and the other hand isn't using a bow, shield or similar; armor follows; skipped when a CEM (Fresh Animations) player model is shown; the local player in F5 with a book and quill open also scribbles. Book tooltip (`ui/book_tooltip.rs`, `app/phases/book_hover.rs`; Options > Controls > Books > Book Tooltip): the book's title and author near the crosshair on a lectern. Vanilla servers never send a lectern's book, so it is learned when you open the lectern and kept on that block until it loses its book. Chiseled bookshelf items aren't sent either, so an occupied slot shows "Book" (the item path stays for servers that do send them). A lectern's book takes `dyed_color` once known (`BlockEntityRenderInfo.tint`). Tests: `player/book_pose`, `ui/book_lectern_tooltip`, `ui/book_shelf_tooltip`. Not done: a singleplayer dye recipe for books.

## GPUI inside the game (removed)

The game once embedded GPUI, Zed's UI framework, as an optional feature
(`eternal-ui`, with a page engine in `ui/menu/eternal/`). No screen used it
after Plugins and Zoom's settings joined Settings on 2026-12-13, so the
crate and its glue were removed on 2026-12-16; they are in git history
before that date. In-game menus use the retained node tree (`eternal-gui`).
The launcher is still a GPUI app, in its own workspace.

## Eternal's menus in the player's language (2026-12-16)

`eternal_text::lang::ui` / `ui_str` look an Eternal label up in the chosen
language: first a language-file entry keyed by the English text itself
(Eternal's own strings; a resource pack can translate them under any
namespace), then vanilla's key whose English is the same text (built on each
load from the `en_us` files: menu keys such as `options.*`, `menu.*`,
`gui.*` win over item or advancement keys with the same words). A trailing
`:` or `...` stays outside the lookup, and a row that dropped vanilla's dots
still finds `Name...`. Settings rows, headings, page titles, sidebar tabs,
search results, the Done button and every `push_button_label` button draw the
translated text, while clicks and the test harness keep matching the English
label. Test: `ui/eternal_settings_language` (German).

The UI node tree (`eternal-gui`) does the same: `Content::translated` makes a
text node from an English label, and a plugin's `text` edit is shown in the
player's language where a language file has it. Node text is measured as it
is drawn, right-to-left runs reordered and Arabic letters joined, so a
column's width fits the shaped text.
