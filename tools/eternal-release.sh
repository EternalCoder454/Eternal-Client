#!/bin/bash
# Publishes an Eternal Client release on the Eterneon Forgejo server, which
# every published build checks before its menu (pomme-install/src/client.rs):
# a newer one replaces its files and it relaunches.
#
#   tools/eternal-release.sh <version> [minecraft]     e.g. 0.2.0 26.4
#
# Builds the commit checked out here (Linux release, Windows cross build)
# with POMME_RELEASE=eternal-v<version>+<minecraft>, so the builds know their
# version and check for updates, then packs
#   eternal-client-linux-x64.zip     eternal-client, libopenal.so
#   eternal-client-windows-x64.zip   Eternal Client.exe, README.txt
#   EternalClient-Setup.msi          the Windows launcher's installer
#                                    (tools/windows/build-launcher.sh)
#   sha256sums.txt
# tags the commit, pushes the tag, and creates the release with the three
# files. A file's name in a zip must stay the same from release to release:
# an update replaces files by name.
#
# Needs: just, zig + cargo-zigbuild (the Windows build), python3, zip, curl,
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

echo "== Linux build of $tag"
(cd "$repo" && just client-build --release)
cp "$target/release/pomme-client" "$out/linux/eternal-client"
cp "$target/release/libopenal.so" "$out/linux/" 2>/dev/null || true

echo "== Windows build of $tag"
mkdir -p "$target/windows/openal"
python3 "$repo/tools/fetch_openal.py" "$target/windows/openal" --classifier natives-windows --require
export CFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
export CXXFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
export POMME_EMBED_OPENAL="$target/windows/openal"
(cd "$repo" && cargo zigbuild -p pomme-client --release --target x86_64-pc-windows-gnu)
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
(cd "$out" && sha256sum eternal-client-linux-x64.zip eternal-client-windows-x64.zip \
    EternalClient-Setup.msi >sha256sums.txt)
cat "$out/sha256sums.txt"

echo "== Publishing $tag"
header=$(mktemp); trap 'rm -f "$header"' EXIT
chmod 600 "$header"
printf 'Authorization: token %s\n' "$(tr -d '[:space:]' <"$token_file")" >"$header"
git -C "$repo" tag -a "$tag" -m "Eternal Client $version (Minecraft $minecraft)" "$commit"
git -C "$repo" push "$remote" "refs/tags/$tag"
body=$(python3 -c 'import json,sys; print(json.dumps({"tag_name": sys.argv[1], "name": sys.argv[1], "body": "Eternal Client " + sys.argv[2] + " for Minecraft " + sys.argv[3] + ".", "target_commitish": sys.argv[4]}))' "$tag" "$version" "$minecraft" "$commit")
release=$(curl -sSf -H @"$header" -H 'Content-Type: application/json' -d "$body" "$api/releases")
id=$(printf '%s' "$release" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
for file in eternal-client-linux-x64.zip eternal-client-windows-x64.zip EternalClient-Setup.msi \
    sha256sums.txt; do
    curl -sSf -H @"$header" -F "attachment=@$out/$file" "$api/releases/$id/assets?name=$file" >/dev/null
    echo "uploaded $file"
done
echo "PUBLISHED $tag"
