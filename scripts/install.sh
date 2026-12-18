#!/usr/bin/env bash
# Builds Eternal Client in release mode and installs it for the current user:
#   ~/.local/bin/eternal-client          the launcher (what the menu entry runs)
#   ~/.local/share/applications/eternal-client.desktop
#   ~/.local/share/icons/hicolor/scalable/apps/eternal-client.svg
#   ~/.local/share/eternal-client/launcher/dist/   the game build, staged
#
# The launcher's Install button copies the staged game build in and downloads
# the Minecraft assets; after a later run of this script it offers Update.
# Needs the build dependencies in BUILDING.md (just, the Vulkan SDK parts,
# shaderc). Game data lives in ~/.local/share/eternal-client.
set -euo pipefail
cd "$(dirname "$0")/.."

# Eternal: ETERNAL_NATIVE=1 tunes the build for this machine
# (-C target-cpu=native) in its own target dir. It's off by default: measured,
# it gave no frame-rate gain and meshed glass about 20% slower.
if [ -n "${ETERNAL_NATIVE:-}" ] && [ "${ETERNAL_NATIVE}" != 0 ]; then
  GAME_TARGET=target/native
  echo "Native build: tuned for this CPU."
  CARGO_TARGET_DIR=target/native RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=native" just client-build --release
else
  GAME_TARGET=target
  just client-build --release
fi
# The launcher is a workspace of its own (GPUI's freetype clashes with the
# client's).
cargo build --release --manifest-path eternal-launcher/Cargo.toml

DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/eternal-client"
DIST_DIR="${DATA_DIR}/launcher/dist"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"
mkdir -p "$DIST_DIR" "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

# Stage the game build for the launcher to install.
VERSION="$(cargo metadata --no-deps --format-version 1 \
  | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="pomme-client"))')"
COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo local)"
if ! git diff --quiet HEAD 2>/dev/null; then COMMIT="${COMMIT}+changes"; fi
BUILD="${COMMIT} $(date -u +%Y-%m-%d\ %H:%M)"
install -m 755 "${GAME_TARGET}/release/pomme-client" "$DIST_DIR/eternal-client-game.new"
mv -f "$DIST_DIR/eternal-client-game.new" "$DIST_DIR/eternal-client-game"
printf '{\n  "version": "%s",\n  "build": "%s"\n}\n' "$VERSION" "$BUILD" > "$DIST_DIR/build.json"

install -m 755 eternal-launcher/target/release/eternal-launcher "$BIN_DIR/eternal-client"
# The user's own icon, if they put one at ${DATA_DIR}/icon.svg (kept out of
# the repository): the menu entry uses it, and the game's window takes the
# PNG rendered from it.
ICON_SRC=packaging/eternal/eternal-client.svg
if [ -f "${DATA_DIR}/icon.svg" ]; then
  ICON_SRC="${DATA_DIR}/icon.svg"
  if command -v magick >/dev/null; then
    magick -background none -density 300 "$ICON_SRC" -resize 256x256 -gravity center -extent 256x256 -depth 8 "PNG32:${DATA_DIR}/icon.png" || true
  fi
fi
install -m 644 "$ICON_SRC" "$ICON_DIR/eternal-client.svg"
# An absolute Exec path, so the menu entry works without ~/.local/bin on PATH.
# The path quoted as the desktop entry spec asks, so a home folder with
# spaces, quotes or & still launches (sed broke on | and &).
EXEC_PATH="${BIN_DIR}/eternal-client" awk 'BEGIN {
        p = ENVIRON["EXEC_PATH"]; q = ""
        for (i = 1; i <= length(p); i++) {
            c = substr(p, i, 1)
            if (c == "\"" || c == "`" || c == "$" || c == "\\") q = q "\\"
            q = q c
        }
    }
    /^Exec=eternal-client/ { sub(/^Exec=eternal-client/, ""); print "Exec=\"" q "\"" $0; next }
    { print }' packaging/eternal/eternal-client.desktop >"$APP_DIR/eternal-client.desktop"
chmod 644 "$APP_DIR/eternal-client.desktop"

command -v update-desktop-database >/dev/null && update-desktop-database "$APP_DIR" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "${HOME}/.local/share/icons/hicolor" || true
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true

echo "Installed the launcher: $BIN_DIR/eternal-client"
echo "Staged game build ${VERSION} (${BUILD}): open Eternal Client and press Install or Update."
