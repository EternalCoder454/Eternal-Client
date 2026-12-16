# Install and launcher

How Eternal Client is installed on Linux and Windows, and what the
launcher (`eternal-launcher/`, a GPUI app with its own Cargo workspace) does:
Play/Install/Update, sign-in, the game log view, its look and assets.

## Install (Linux)

You need the build dependencies in [BUILDING.md](../../BUILDING.md). Then run:

```bash
scripts/install.sh
```

The script does three things:

- builds the game and the launcher in release mode
- installs the launcher as `~/.local/bin/eternal-client`, with an **Eternal
  Client** entry in your app menu
- stages the game build for the launcher in
  `~/.local/share/eternal-client/launcher/dist`

Open Eternal Client from the menu. Its one button changes with what the game
needs:

- **Install** copies the game in and downloads the Minecraft assets it draws
  with.
- **Update** appears after a later `scripts/install.sh` has staged a newer
  build.
- **Play** starts the game.

From the launcher you can:

- sign in with a Microsoft account (top right)
- choose where Play goes: the title screen, one of your servers or one of your
  worlds
- use the gear menu to repair the game files, open the game folder, plugins
  folder or log file, or change what happens when the game starts (below)
- watch the game's log as it runs, with "Show the game log while playing" in
  the gear menu

When the game starts, the launcher gets out of the way: its window goes
away and comes back when the game exits, the way Prism Launcher's does. If
the game crashed, the launcher comes back showing its log. Two settings in
the gear menu change this (turning one on turns the other off):

- **Show the game log while playing** keeps the window open on the game's
  log instead. Lines stream in as the game writes them, coloured by level
  (errors red, warnings amber, debug and trace dim), in JetBrains Mono. The
  view follows the end while you're at the bottom; scroll up and it stays
  put, and **Jump to end** follows again. You can filter the lines by text
  and by level, turn line wrapping off (then it scrolls sideways), copy the
  lines shown, clear the view, and open the log file or its folder. When
  the game exits the view says how (in red if it crashed) and stays until
  you close it or play again. It keeps the newest 50,000 lines; the file
  keeps them all.
- **Close the launcher when the game starts** quits the launcher outright.

The launcher reads the game's output through pipes and writes it to
`~/.local/share/eternal-client/launcher/latest.log`, colour codes stripped,
whether the log view is open or not. The game prints info and above there
unless `RUST_LOG` asks for more; its own log in `profiles/default/logs` has
debug lines too. Closing the launcher's window while the
game runs keeps the launcher going, out of sight, until the game exits, so
the game's output always has somewhere to go.

To remove the launcher and the installed game, run:

```bash
scripts/uninstall.sh
```

Your worlds, settings, accounts and assets stay in
`~/.local/share/eternal-client`.

## Windows installer (2026-12-16)

`tools/windows/build-launcher.sh <version>` builds `EternalClient-Setup.msi`:
the launcher cross-built for Windows, installed to Program Files with Start
Menu and Desktop shortcuts. The launcher, when nothing is staged locally,
installs and updates the game from the newest release on the server
(`eternal-launcher/src/game.rs`). `tools/eternal-release.sh` publishes the
MSI with each release. Untested on real Windows so far.

## Look and assets

- **Launcher look**: the launcher uses Prism Launcher's dark palette as the user's screenshot shows it (all colours in `eternal-launcher/src/theme.rs`, 4 px flat corners), and shows the user's Minecraft icon from `$XDG_DATA_HOME/eternal-client/icon.png` beside the logo (none if the file is missing; `install.sh` renders it as 8-bit RGBA from `icon.svg`). The icon stays out of the repository. gpui offers no Wayland window icon, so the taskbar takes it from the desktop file through `app_id`.

- **Eternal Client logo** (`pomme-client/assets/gui/title/eternal_title.png`, `eternal-launcher/assets/brand.png`, the user's own artwork): the title screen draws the Eternal Client / Rust Edition logo where vanilla draws `minecraft.png` and its edition strip (`SpriteId::EternalTitle`, embedded as `pomme:gui/title/eternal_title.png`, 1024x256 with the art in the top 176 rows, so vanilla's 44/64 crop fits it exactly; a resource pack can replace it at that id). The launcher shows the wide version top left at 502x106, half its pixels, so it is 1:1 on a 2x display and an even 2x2 average on a 1x one; its left edge lines up with the big button and its top with the account box. The launcher no longer shows the Minecraft icon beside the logo. Tests: `ui/title_screen`, and `LAUNCHER_SHOT_DIR=<dir> cargo test launcher_shot` in `eternal-launcher` (headless, empty data folder, no real account).

- **Window icon** (`app/window_icon.rs`): a user icon at `~/.local/share/eternal-client/icon.svg` (kept out of the repository) is installed as the menu entry's icon by `scripts/install.sh`, which also renders `icon.png` for the game window. The game window carries the app id `eternal-client` on Linux so docks match it to the menu entry.

The launcher's background painting is in
`eternal-launcher/assets/background.jpg`. Body text uses Open Sans Medium, the
logo, main button and headings use Montserrat SemiBold, and the game log uses
JetBrains Mono Regular and Bold. All three are under the SIL Open Font License
(`eternal-launcher/assets/fonts/OpenSans-OFL.txt`,
`eternal-launcher/assets/fonts/Montserrat-OFL.txt`,
`eternal-launcher/assets/fonts/JetBrainsMono-OFL.txt`). The settings button's
gear is Lucide's `settings` icon (ISC License), as
`eternal-launcher/assets/icons/gear.svg`. All four are listed in
`THIRD_PARTY_LICENSES.md`.

## Game log

- **Launcher game log** (`eternal-launcher/src/log_view.rs`, `log_rows.rs`, `log_search.rs`, `log_style.rs`; Prism's log page as the model, our own code): a virtualised monospace view with one slim toolbar (search with match count and next/previous, level chips with counts, Autoscroll/Wrap/Time toggles, Copy, Clear, Open file). Repeated lines fold into ×N, stack traces group under their line and long ones collapse, warn and error rows get a faint tint and a coloured left bar, chat keeps its § colours, and a "↓ N new lines" pill shows only when scrolled up. Holds 200k lines; Ctrl+F, Esc and Ctrl+C work.

- **Coloured chat in the launcher's game log** (`ui/chat_log.rs`, `eternal-launcher/src/mc_codes.rs`): chat lines are logged with their colours and styles as legacy `§` codes (`§x§R§R§G§G§B§B` for hex colours), and the launcher's log view draws `§`/`&` codes, `§x` hex and `§#`/`&#RRGGBB` as colours, bold, italic, underline and strikethrough, with the codes hidden. Search and copy see the plain text.
