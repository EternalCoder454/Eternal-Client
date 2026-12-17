#!/bin/bash
# Publishes an Eternal Client release on the Eterneon Forgejo server, which
# every published build checks before its menu (pomme-install/src/client.rs):
# a newer one replaces its files and it relaunches.
#
#   tools/eternal-release.sh <version> [minecraft]     e.g. 0.2.0 26.4
#
# Builds the commit checked out here with POMME_RELEASE=eternal-v<version>+
# <minecraft>, so the builds know their version and check for updates, then
# packs, for the release's page on the server:
#   EternalClient-Setup.msi                  Windows: the launcher's installer
#                                            (tools/windows/build-launcher.sh)
#   eternal-client_<version>_amd64.deb       Linux launcher: Debian, Ubuntu, Mint
#   eternal-client-<version>-1.x86_64.rpm    Linux launcher: Fedora, openSUSE
#   eternal-client-linux-x64.tar.gz          Linux launcher: any distro
#                                            (tools/linux/package.sh)
#   eternal-client-linux-x64.zip             the game, which launchers and
#   eternal-client-windows-x64.zip           older builds update from
#   sha256sums.txt
# Linux builds link against glibc 2.31 with zig, so they run on distros from
# 2020 on (Ubuntu 20.04, Debian 11, RHEL 9, and every newer Fedora, Arch,
# openSUSE, Mint); OpenAL is embedded, so the game is one file.
# tags the commit, pushes the tag, and creates the release with the three
# files. A file's name in a zip must stay the same from release to release:
# an update replaces files by name.
#
# Needs: zig + cargo-zigbuild, python3, zip, curl, rpmbuild, ar,
# and a Forgejo access token with write:repository in
# ~/.config/eternal-client/forgejo-token (or $ETERNAL_FORGEJO_TOKEN_FILE).
# Players need no account: the server must let anyone read the repository
# and its releases.
set -euo pipefail

version=${1:?usage: tools/eternal-release.sh <version> [minecraft]}
minecraft=${2:-26.4}
tag="eternal-v$version+$minecraft"
api="https://repository.eterneon.net/api/v1/repos/eterneon/Eternal-Client"
token_file=${ETERNAL_FORGEJO_TOKEN_FILE:-$HOME/.config/eternal-client/forgejo-token}
remote=${ETERNAL_RELEASE_REMOTE:-origin}

repo=$(git rev-parse --show-toplevel)
target=${CARGO_TARGET_DIR:-$repo/target}
out="$target/eternal-release/$tag"
[ -s "$token_file" ] || { echo "No Forgejo token in $token_file"; exit 1; }
[ -z "$(git -C "$repo" status --porcelain --untracked-files=no)" ] \
    || { echo "Commit or stash your changes first: the release is built from HEAD."; exit 1; }
if git -C "$repo" rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "Tag $tag exists already"; exit 1
fi
commit=$(git -C "$repo" rev-parse HEAD)
rm -rf "$out"; mkdir -p "$out/linux" "$out/windows"
export POMME_RELEASE="$tag" CARGO_TARGET_DIR="$target"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-8}
export PATH="${ZIG_DIR:-$HOME/.cache/eternal-dev/zig-x86_64-linux-0.17.1}:$PATH"
linux_target=x86_64-unknown-linux-gnu.2.31

# A release build's final link needs several GB; under a cap, running out
# kills the build rather than freezing the desktop.
heavy() {
    if command -v systemd-run >/dev/null; then
        systemd-run --user --scope -q -p MemoryMax="${BUILD_MEM_MAX:-12G}" -p MemorySwapMax=0 "$@"
    else
        "$@"
    fi
}

echo "== Linux build of $tag"
mkdir -p "$target/linux/openal"
rm -f "$target/linux/openal/"*
python3 "$repo/tools/fetch_openal.py" "$target/linux/openal" --classifier natives-linux --require
(cd "$repo" && POMME_EMBED_OPENAL="$target/linux/openal" \
    heavy cargo zigbuild -p pomme-client --release --target "$linux_target")
cp "$target/x86_64-unknown-linux-gnu/release/pomme-client" "$out/linux/eternal-client"

echo "== The launcher for Linux"
# This machine's own libraries (libxkbcommon) may want a newer glibc than
# the target; only the player's copies load at run time, so lld may let
# their undefined symbols through.
# The launcher is a workspace of its own and always builds in its own
# target folder, whatever CARGO_TARGET_DIR says for the game.
(cd "$repo/eternal-launcher" && CARGO_TARGET_DIR="$repo/eternal-launcher/target" \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Z threads=8 -C link-arg=-Wl,--allow-shlib-undefined" \
    heavy cargo zigbuild --release --target "$linux_target")
"$repo/tools/linux/package.sh" "$version" \
    "$repo/eternal-launcher/target/x86_64-unknown-linux-gnu/release/eternal-launcher" "$out"

echo "== Windows build of $tag"
mkdir -p "$target/windows/openal"
python3 "$repo/tools/fetch_openal.py" "$target/windows/openal" --classifier natives-windows --require
export CFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
export CXXFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
export POMME_EMBED_OPENAL="$target/windows/openal"
(cd "$repo" && heavy cargo zigbuild -p pomme-client --release --target x86_64-pc-windows-gnu)
cp "$target/x86_64-pc-windows-gnu/release/pomme-client.exe" "$out/windows/Eternal Client.exe"
cat >"$out/windows/README.txt" <<EOF
Eternal Client $version (Minecraft $minecraft)

Run "Eternal Client.exe". It signs in with your Microsoft account and
downloads the game's assets on first start. Keep this folder where it is:
on start, the client checks for a newer release, updates these files and
restarts itself.
EOF

echo "== Windows launcher installer"
"$repo/tools/windows/build-launcher.sh" "$version" "$out"

echo "== Packing"
(cd "$out/linux" && zip -q -9 ../eternal-client-linux-x64.zip ./*)
(cd "$out/windows" && zip -q -9 ../eternal-client-windows-x64.zip ./*)
deb="eternal-client_${version}_amd64.deb"
rpm="eternal-client-$version-1.x86_64.rpm"
files=(EternalClient-Setup.msi "$deb" "$rpm" eternal-client-linux-x64.tar.gz
    eternal-client-linux-x64.zip eternal-client-windows-x64.zip)
(cd "$out" && sha256sum "${files[@]}" >sha256sums.txt)
cat "$out/sha256sums.txt"

echo "== Publishing $tag"
header=$(mktemp); trap 'rm -f "$header"' EXIT
chmod 600 "$header"
printf 'Authorization: token %s\n' "$(tr -d '[:space:]' <"$token_file")" >"$header"
git -C "$repo" tag -a "$tag" -m "Eternal Client $version (Minecraft $minecraft)" "$commit"
git -C "$repo" push "$remote" "refs/tags/$tag"
notes="Eternal Client $version for Minecraft $minecraft.

**Windows:** download and run \`EternalClient-Setup.msi\`.

**Linux** (x86_64, any distro from 2020 on, needs a Vulkan driver):
- Debian, Ubuntu, Mint, Pop!_OS: \`$deb\`
- Fedora, openSUSE, RHEL-likes: \`$rpm\`
- Anything else: \`eternal-client-linux-x64.tar.gz\`, unpack it and run \`./install.sh\`

The launcher downloads the game and keeps it up to date. The \`.zip\` files are the game itself, which the launcher fetches; you don't need them."
body=$(python3 -c 'import json,sys; print(json.dumps({"tag_name": sys.argv[1], "name": "Eternal Client " + sys.argv[2], "body": sys.argv[3], "target_commitish": sys.argv[4]}))' "$tag" "$version" "$notes" "$commit")
release=$(curl -sSf -H @"$header" -H 'Content-Type: application/json' -d "$body" "$api/releases")
id=$(printf '%s' "$release" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
for file in "${files[@]}" sha256sums.txt; do
    curl -sSf -H @"$header" -F "attachment=@$out/$file" "$api/releases/$id/assets?name=$file" >/dev/null
    echo "uploaded $file"
done
echo "PUBLISHED $tag"
