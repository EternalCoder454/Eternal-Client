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
# Every release says what changed: docs/eternal/releases/README.md.
changelog="$repo/docs/eternal/releases/$version.md"
[ -s "$changelog" ] || { echo "Write $changelog first (what changed, for players): rename docs/eternal/releases/unreleased.md and commit it."; exit 1; }
[ -z "$(git -C "$repo" status --porcelain --untracked-files=no)" ] \
    || { echo "Commit or stash your changes first: the release is built from HEAD."; exit 1; }
if git -C "$repo" rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "Tag $tag exists already"; exit 1
fi
commit=$(git -C "$repo" rev-parse HEAD)
rm -rf "$out"; mkdir -p "$out/linux" "$out/windows"
export POMME_RELEASE="$tag" CARGO_TARGET_DIR="$target"
export PATH="${ZIG_DIR:-$HOME/.cache/eternal-dev/zig-x86_64-linux-0.17.1}:$PATH"
linux_target=x86_64-unknown-linux-gnu.2.31

# A release build's final link needs several GB; under a cap, running out
# kills the build rather than freezing the desktop. The cap is what's free
# less 2 GB for the desktop and whatever else is open (a game, a VM), 8 to
# 10 GB: the final whole-program optimisation needs 6 to 8 GB however few
# jobs run. The compile jobs fit the cap, about a GB each, 2 to 8.
heavy() {
    local gb jobs
    until [ "$(awk '/MemAvailable/ {print int($2 / 1048576)}' /proc/meminfo)" -ge 10 ]; do
        echo "== Waiting for 10 GB of free memory"
        sleep 30
    done
    gb=${BUILD_MEM_MAX:-}; gb=${gb%G}
    if [ -z "$gb" ]; then
        gb=$(( $(awk '/MemAvailable/ {print int($2 / 1048576)}' /proc/meminfo) - 2 ))
        [ "$gb" -gt 10 ] && gb=10
        [ "$gb" -lt 8 ] && gb=8
    fi
    jobs=${CARGO_BUILD_JOBS:-$(( gb - 2 ))}
    [ "$jobs" -gt 8 ] && jobs=8
    [ "$jobs" -lt 2 ] && jobs=2
    echo "== Building with $jobs jobs in ${gb} GB"
    if command -v systemd-run >/dev/null; then
        CARGO_BUILD_JOBS=$jobs systemd-run --user --scope -q -p MemoryMax="${gb}G" -p MemorySwapMax=0 "$@"
    else
        CARGO_BUILD_JOBS=$jobs "$@"
    fi
}

# OpenAL for a platform into `dir`, replaced only when it changed: a new
# file would recompile eternal-audio and everything above it.
stage_openal() {
    local classifier=$1 dir=$2 fresh
    fresh=$(mktemp -d)
    python3 "$repo/tools/fetch_openal.py" "$fresh" --classifier "$classifier" --require >/dev/null
    mkdir -p "$dir"
    if ! diff -rq "$fresh" "$dir" >/dev/null 2>&1; then
        rm -f "$dir"/*
        cp "$fresh"/* "$dir"/
    fi
    rm -rf "$fresh"
}

# This machine's own libraries (libxkbcommon) may want a newer glibc than
# the target; only the player's copies load at run time, so lld may let
# their undefined symbols through. The launcher is a workspace of its own
# and always builds in its own target folder.
build_linux() {
    echo "== Linux build of $tag"
    stage_openal natives-linux "$target/linux/openal"
    (cd "$repo" && POMME_EMBED_OPENAL="$target/linux/openal" \
        heavy cargo zigbuild -p pomme-client --release --target "$linux_target")
    cp "$target/x86_64-unknown-linux-gnu/release/pomme-client" "$out/linux/eternal-client"
    echo "== The launcher for Linux"
    (cd "$repo/eternal-launcher" && CARGO_TARGET_DIR="$repo/eternal-launcher/target" \
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Z threads=8 -C link-arg=-Wl,--allow-shlib-undefined" \
        heavy cargo zigbuild --release --target "$linux_target")
    "$repo/tools/linux/package.sh" "$version" \
        "$repo/eternal-launcher/target/x86_64-unknown-linux-gnu/release/eternal-launcher" "$out"
}

# Its own target folder, so it can build beside the Linux one: cargo locks a
# target folder's host build scripts.
build_windows() {
    echo "== Windows build of $tag"
    stage_openal natives-windows "$target/windows/openal"
    (cd "$repo" && CARGO_TARGET_DIR="$target/windows-release" \
        POMME_EMBED_OPENAL="$target/windows/openal" \
        CFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time" \
        CXXFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time" \
        heavy cargo zigbuild -p pomme-client --release --target x86_64-pc-windows-gnu)
    cp "$target/windows-release/x86_64-pc-windows-gnu/release/pomme-client.exe" \
        "$out/windows/Eternal Client.exe"
    # Mesa's Vulkan drivers, for Windows without a working one (Sandbox, VMs).
    "$repo/tools/windows/fetch-mesa.sh" "$out/windows"
    printf '%s\n' "Eternal Client $version (Minecraft $minecraft)" "" \
        'Run "Eternal Client.exe". It signs in with your Microsoft account and' \
        "downloads the game's assets on first start. Keep this folder where it is:" \
        'on start, the client checks for a newer release, updates these files and' \
        'restarts itself.' >"$out/windows/README.txt"
    echo "== Windows launcher installer"
    "$repo/tools/windows/build-launcher.sh" "$version" "$out"
}

# Linux and Windows build side by side when there's room for both: each
# peaked near 6 GB, so each gets an 8 GB cap and together they stay under
# what's free. A platform that fails there (out of its cap, most likely)
# builds again alone with the usual cap.
started=$(date +%s)
available=$(awk '/MemAvailable/ {print int($2 / 1048576)}' /proc/meminfo)
if [ "${ETERNAL_RELEASE_SERIAL:-}" = 1 ] || [ "$available" -lt 20 ]; then
    echo "== Building one platform at a time (${available} GB free)"
    build_linux
    build_windows
else
    echo "== Building Linux and Windows side by side (${available} GB free)"
    BUILD_MEM_MAX=8G build_linux >"$out/linux.log" 2>&1 &
    linux_pid=$!
    BUILD_MEM_MAX=8G build_windows >"$out/windows.log" 2>&1 &
    windows_pid=$!
    linux_ok=1 windows_ok=1
    wait "$linux_pid" || linux_ok=0
    wait "$windows_pid" || windows_ok=0
    grep -h '^==' "$out/linux.log" "$out/windows.log" || true
    if [ "$linux_ok" = 0 ]; then
        echo "== Linux failed side by side; building it alone (end of its log:)"
        tail -15 "$out/linux.log"
        build_linux
    fi
    if [ "$windows_ok" = 0 ]; then
        echo "== Windows failed side by side; building it alone (end of its log:)"
        tail -15 "$out/windows.log"
        build_windows
    fi
fi
echo "== Built in $(( $(date +%s) - started )) s"

echo "== Packing"
(cd "$out/linux" && zip -q -9 ../eternal-client-linux-x64.zip ./*)
(cd "$out/windows" && zip -q -9 ../eternal-client-windows-x64.zip ./*)
deb="eternal-client_${version}_amd64.deb"
rpm="eternal-client-$version-1.x86_64.rpm"
files=(EternalClient-Setup.msi "$deb" "$rpm" eternal-client-linux-x64.tar.gz
    eternal-client-linux-x64.zip eternal-client-windows-x64.zip)
(cd "$out" && sha256sum "${files[@]}" >sha256sums.txt)
cat "$out/sha256sums.txt"

if [ "${ETERNAL_RELEASE_DRY_RUN:-}" = 1 ]; then
    echo "DRY RUN: built $tag in $out; nothing tagged or published"
    exit 0
fi

echo "== Publishing $tag"
changes=$(cat "$changelog")
header=$(mktemp); trap 'rm -f "$header"' EXIT
chmod 600 "$header"
printf 'Authorization: token %s\n' "$(tr -d '[:space:]' <"$token_file")" >"$header"
git -C "$repo" tag -a "$tag" -m "Eternal Client $version (Minecraft $minecraft)" "$commit"
git -C "$repo" push "$remote" "refs/tags/$tag"
notes="Eternal Client $version for Minecraft $minecraft.

## What's new

$changes

**Windows:** download and run \`EternalClient-Setup.msi\`.

**Linux** (x86_64, any distro from 2020 on, needs a Vulkan driver):
- Debian, Ubuntu, Mint, Pop!_OS: \`$deb\`
- Fedora, openSUSE, RHEL-likes: \`$rpm\`
- Anything else: \`eternal-client-linux-x64.tar.gz\`, unpack it and run \`./install.sh\`

The launcher downloads the game and keeps it up to date. The \`.zip\` files are the game itself, which the launcher fetches; you don't need them."
body=$(python3 -c 'import json,sys; print(json.dumps({"tag_name": sys.argv[1], "name": "Eternal Client " + sys.argv[2], "body": sys.argv[3], "target_commitish": sys.argv[4], "draft": True}))' "$tag" "$version" "$notes" "$commit")
release=$(curl -sSf -H @"$header" -H 'Content-Type: application/json' -d "$body" "$api/releases")
id=$(printf '%s' "$release" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
for file in "${files[@]}" sha256sums.txt; do
    curl -sSf -H @"$header" -F "attachment=@$out/$file" "$api/releases/$id/assets?name=$file" >/dev/null
    echo "uploaded $file"
done
# Publish atomically once every asset and sha256sums.txt are uploaded so
# updaters and the Forgejo-to-GitHub release mirror never see a half-uploaded release.
curl -sSf -X PATCH -H @"$header" -H 'Content-Type: application/json' -d '{"draft":false}' "$api/releases/$id" >/dev/null
echo "PUBLISHED $tag"
