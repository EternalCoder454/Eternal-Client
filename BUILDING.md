# Building Pomme

## Layout

```bash
pomme-client/         # Minecraft client (Rust, Vulkan)
pomme-android/        # Android entry point and APK project (see its README)
pomme-ios/            # iOS entry point and Xcode project (see its README)
pomme-auth/           # Microsoft sign-in
pomme-install/        # Downloads a version's assets and Pomme's own releases
pomme-protocol/       # Per-version protocol data and wire encoding
pomme-dirs/           # The data folder layout
pomme-block/          # The block state id type; block tables are Pomme's own
pomme-singleplayer/   # Runs SteelMC in-process as the integrated server
pomme-gpu-allocator/  # Vendored fork of the gpu-allocator crate
third_party/SteelMC/  # SteelMC submodule
packaging/            # Release installers: the macOS dmg, Windows setup and Linux AppImage
tools/                # protogen, blockgen, stategen, and the OpenAL fetch script
```

The client is a standalone app: it signs in with a Microsoft account,
downloads a version's assets on first start, and release builds keep
themselves up to date.

Before building, you must have [just](https://github.com/casey/just) installed.
The Rust toolchain is pinned in `rust-toolchain.toml`; rustup picks it up.

## Building the client

Requires the [Vulkan SDK](https://vulkan.lunarg.com/) and Python (to stage
OpenAL Soft next to the binary; without it the client runs with audio disabled).

On Linux, source the Vulkan SDK's `setup-env.sh` into the current Bash shell
before running client builds or `just client-pre-pr`.
For builds run from an editor or agent, launch it from the configured environment
so its build processes inherit the SDK variables.

Clone with submodules, since singleplayer builds SteelMC by default. Eternal
Client's SteelMC (upstream plus Eternal's patches) lives next to this
repository on the same server, and the submodule follows the URL you cloned
with:

```bash
git clone --recurse-submodules ssh://git@repository.eterneon.net:2222/eterneon/Eternal-Client.git
cd Eternal-Client
# or, on an existing clone
git submodule update --init
```

The development branch is `eternal-client`.

SteelMC's first build downloads the Minecraft server jar and generates registry
source, so expect it to take a while. To skip building it (the submodule must
still be checked out):

```bash
just client-build --no-default-features
```

Otherwise:

```bash
just client-build --release
```

## Running

### Client

The client needs Minecraft's assets, for which you have 2 options:

1. Let it download them on first start, into the data folder:

   ```bash
   just client-dev -- --username Steve
   ```

2. If you're on linux, extract the vanilla 26.3 assets from `.minecraft/` to `reference/`:

   ```bash
   mkdir -p reference/assets/indexes
   mkdir -p reference/assets/objects
   mkdir -p reference/versions/26.3/extracted
   mkdir -p reference/game-dir

   # 34 is the asset index id for 26.3
   cp ~/.minecraft/assets/indexes/34.json reference/assets/indexes/26.3.json
   cp -r ~/.minecraft/assets/objects/. reference/assets/objects/
   cp ~/.minecraft/versions/26.3/26.3.jar reference/versions/26.3/
   unzip reference/versions/26.3/26.3.jar 'assets/*' -d reference/versions/26.3/extracted/
   echo 26.3 > reference/versions/26.3/extracted/.extracted
   ```

   Then you can run the client with:

   ```bash
   just client-dev -- --version 26.3 \
     --assets-dir $PWD/reference/assets \
     --versions-dir $PWD/reference/versions \
     --game-dir $PWD/reference/game-dir
   ```

`--width` and `--height` set the window's starting size in logical pixels
(default 854 × 480), for example to test the UI at a fixed size:

```bash
just client-dev -- --width 1280 --height 720
```

They only apply on desktop, and don't change saved settings or fullscreen.

### Data folder

The client keeps its files in one per-user folder: `%LOCALAPPDATA%\Pomme` on
Windows, `~/Library/Application Support/Pomme` on macOS and
`~/.local/share/pomme` on Linux. An older `.pomme` folder is moved into it on
first launch.

```
minecraft/assets/     asset index and objects
minecraft/versions/   each version's json, jar and extracted assets
pomme-assets/         Pomme's branded assets
profiles/<name>/      options, servers, saves, screenshots, logs, mods, packs
cache/<version>/      rebuildable; safe to delete
launcher/             left by the old launcher: its settings, installations and client builds
```

### Android

An early arm64 build with touch controls; setup and limitations are in
[`pomme-android/README.md`](pomme-android/README.md).

### iOS

An early iPhone and iPad build with the same touch controls, plus TestFlight
archives; setup and limitations are in [`pomme-ios/README.md`](pomme-ios/README.md).

## Development commands

Run `just` with no arguments to list every recipe. The common ones:

- `just client-dev` / `just client-build` / `just client-release`: run, build, or benchmark the client; flags forward after `--`, e.g. `just client-dev -- --username Steve`
- `just bench [filter]`: headless CPU benchmarks of the mesher, fade rebuild and cave culling
- `just chunk-bench [rd]`: times loading every chunk in render distance `rd` (16 by default) with no window or GPU, in a fixed-seed world or a server passed after the distance, e.g. `just chunk-bench 16 --quick-access-multiplayer dev.pomme.rs`; `just chunk-bench-windowed` runs it in the window for frame times. Results go to `chunk_load.json` in the game folder
- `just client-pre-pr`: the fmt, clippy, and test checks CI enforces
- `just protogen` / `just registrygen` / `just knownpackgen` / `just blockgen` / `just stategen`: regenerate a version's packet-id, registry, known-pack, block-state, and per-state property tables from `reference/<version>/`; `stategen` runs vanilla's own code and needs JDK 25 (`just jdk=<bin dir> stategen`, Windows only)

## Releasing

Published builds update themselves: before the menu, a build made with
`POMME_RELEASE` set checks the Eterneon Forgejo server's releases
(`pomme-install/src/client.rs`). A newer `eternal-v<version>+<minecraft>`
release's zip for its platform, checked against the release's
`sha256sums.txt`, replaces its files, and it relaunches. Local and dev
builds have no `POMME_RELEASE` and never update.

To publish one from a clean checkout of the commit:

```bash
tools/eternal-release.sh 0.2.0 26.4
```

It builds Linux and Windows with zig and `cargo-zigbuild`, tags and pushes
`eternal-v0.2.0+26.4`, and creates the release on the repository's Releases
page with:

| File | For |
|---|---|
| `EternalClient-Setup.msi` | Windows players: the launcher's installer |
| `eternal-client_<version>_amd64.deb` | Debian, Ubuntu, Mint, Pop!_OS |
| `eternal-client-<version>-1.x86_64.rpm` | Fedora, openSUSE, RHEL-likes |
| `eternal-client-linux-x64.tar.gz` | any other distro: unpack, `./install.sh` (per user, no root) |
| `eternal-client-{linux,windows}-x64.zip` | the game itself, which launchers and older builds update from |
| `sha256sums.txt` | checksums the updater checks against |

Linux builds link against glibc 2.31 (`x86_64-unknown-linux-gnu.2.31`), so
they need only glibc 2.30: Ubuntu 20.04, Debian 11, RHEL 9 and anything
newer. Beyond glibc they need libudev and libdbus (the game), libxcb and
libxkbcommon (the launcher), and on X11 libxkbcommon-x11 and libXcursor
(loaded by the window code when the game starts), which every desktop
distro has, systemd or not, plus a Vulkan driver. Minimal containers
(debian-slim, distrobox) may lack libudev or libdbus. OpenAL is embedded, so the game is one file.
`tools/linux/package.sh <version> <launcher>` makes the three Linux
packages alone (needs `ar` and `rpmbuild`); each carries the GPL-3.0 license,
and the `.tar.gz`'s `install.sh` names any library the system lacks.
Tested 2026-12-16 in containers: the `.deb` on Ubuntu 20.04 and Debian 11,
the `.rpm` on Fedora 44 and openSUSE Tumbleweed, the `.tar.gz` on Arch;
each installed, and the launcher and the game found every library and
symbol and started.

Speed: with 20 GB or more free, Linux and Windows build at the same time,
each in its own target folder (`target/windows-release` for Windows) and
under an 8 GB memory cap; a platform that fails that way builds again alone.
With less free memory, or `ETERNAL_RELEASE_SERIAL=1`, they build one after
the other under a 10 GB cap (`BUILD_MEM_MAX`). Either way an LTO link that
runs out is killed instead of freezing the desktop. The version is read only
in `pomme-client/src/main.rs`, so a new version recompiles that one file;
the time goes on crates whose code changed. `ETERNAL_RELEASE_DRY_RUN=1`
builds everything without tagging or publishing.

Windows players install with `EternalClient-Setup.msi`: it puts the
launcher in Program Files with Start Menu and Desktop shortcuts, and the
launcher downloads the game from the newest release and keeps it current.
`tools/windows/build-launcher.sh <version>` builds the installer alone. It
cross-builds the launcher and needs Fedora's `msitools`, `vkd3d-compiler`
and `mingw64-binutils` (for `wixl`, GPUI's Direct3D shaders and its
Windows manifest); the script's header says where it looks for them. It needs a Forgejo access token with `write:repository`
in `~/.config/eternal-client/forgejo-token`. Players need no account, so the
server has to let anyone read the repository and its releases.
