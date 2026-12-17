#!/bin/bash
# Builds eternal-localserver/assets/eternal-mods-command.jar, the /mods
# command every Fabric world's server gets. Needs a JDK 25 (javac) and a
# Fabric 26.x server folder that has started once (for the game, loader,
# Brigadier and Fabric API jars to compile against):
#   build.sh <jdk-bin-dir> <fabric-server-dir>
# Minecraft 26.x ships unobfuscated, so it compiles straight against the
# server jar; Fabric runs it with no remapping.
set -euo pipefail
JDK=$1; SRV=$2
HERE=$(cd "$(dirname "$0")" && pwd)
OUT="$HERE/../../eternal-localserver/assets/eternal-mods-command.jar"
WORK=$(mktemp -d); trap 'rm -rf "$WORK"' EXIT
GAME=$(ls "$SRV"/versions/*/server-*.jar | head -1)
LOADER=$(find "$SRV/libraries" -name 'fabric-loader-*.jar' | head -1)
BRIG=$(find "$SRV/libraries" -name 'brigadier-*.jar' | head -1)
DFU=$(find "$SRV/libraries" -name 'datafixerupper-*.jar' | head -1)
API=$(ls "$SRV"/mods/fabric-api-*.jar | head -1)
(cd "$WORK" && unzip -q -o "$API" 'META-INF/jars/fabric-command-api-v2-*' 'META-INF/jars/fabric-api-base-*')
CP="$GAME:$LOADER:$BRIG:$DFU:$(ls "$WORK"/META-INF/jars/*.jar | tr '\n' ':')"
mkdir -p "$WORK/classes"
mapfile -d '' SOURCES < <(find "$HERE/src" -name '*.java' -print0)
"$JDK/javac" --release 25 -nowarn -cp "$CP" -d "$WORK/classes" "${SOURCES[@]}"
cp "$HERE/fabric.mod.json" "$WORK/classes/"
(cd "$WORK/classes" && "$JDK/jar" --create --file "$OUT" --date=2026-01-01T00:00:00Z .)
echo "built $OUT ($(stat -c %s "$OUT") bytes)"
