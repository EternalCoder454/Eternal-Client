#!/usr/bin/env bash
# Eternal: profile-guided build of the client (`just pgo`).
#   1. builds an instrumented client (target/pgo-gen),
#   2. runs a training workload headless in cage: the perf scenes, a cpu-bench
#      mesh run and a short integrated-server worldgen run,
#   3. merges the profiles with llvm-profdata (rustup component llvm-tools),
#   4. rebuilds with the profile in target/pgo/ (`pgo` cargo profile: fat LTO).
# The merged profile stays at target/pgo-data/merged.profdata; scripts/install.sh
# uses it when it exists (ETERNAL_PGO=0 skips). ETERNAL_PORTABLE=1 drops
# target-cpu=native. Needs cage and the in-game test setup (tests/ingame/README.md).
# PGO_SKIP_TRAIN=1 only rebuilds from the profile already there. The raw profiles
# are deleted after the merge; the instrumented build (target/pgo-gen) is kept.
set -euo pipefail
cd "$(dirname "$0")/.."

CPU="-Ctarget-cpu=native"
[ -n "${ETERNAL_PORTABLE:-}" ] && [ "${ETERNAL_PORTABLE}" != 0 ] && CPU=""
# RUSTFLAGS splits on spaces and this checkout's path may have one, so the flags
# go through CARGO_ENCODED_RUSTFLAGS (separated by 0x1f).
flags() { local out="$1"; [ -n "$CPU" ] && out="$CPU"$'\x1f'"$out"; printf '%s' "$out"; }
DATA=target/pgo-data
RAW="$PWD/$DATA/raw"
GEN=target/pgo-gen
FEATURES="test-harness,cpu-bench"
SCRIPTS=${PGO_SCRIPTS:-"perf/uncapped perf/eternal_lobby_heavy perf/pgo_worldgen"}

SYSROOT="$(rustc --print sysroot)"
PROFDATA="$(find "$SYSROOT" -name llvm-profdata -type f | head -n1)"
[ -n "$PROFDATA" ] || { echo "llvm-profdata missing: rustup component add llvm-tools" >&2; exit 1; }

if [ -z "${PGO_SKIP_TRAIN:-}" ]; then
  rm -rf "$DATA"; mkdir -p "$RAW"
  CARGO_TARGET_DIR="$GEN" CARGO_ENCODED_RUSTFLAGS="$(flags "-Cprofile-generate=$RAW")" \
    nice -n 10 cargo build --profile pgo -p pomme-client --features "$FEATURES"
  BIN="$PWD/$GEN/pgo/pomme-client"

  export ALSOFT_DRIVERS=null PULSE_SERVER=unix:/nonexistent PIPEWIRE_REMOTE=/nonexistent
  if [ -d "$HOME/.cache/eternal-dev/jdk" ]; then
    export JAVA_HOME="$HOME/.cache/eternal-dev/jdk" PATH="$HOME/.cache/eternal-dev/jdk/bin:$PATH"
  fi
  # The bench writes files: keep it off the real profile.
  SCRATCH="$(mktemp -d)"; trap 'rm -rf "$SCRATCH"' EXIT
  # The assets are only read, through a link, so the real profile stays as it is.
  REAL_DATA="${XDG_DATA_HOME:-$HOME/.local/share}/eternal-client"
  mkdir -p "$SCRATCH/eternal-client"
  [ -d "$REAL_DATA/minecraft" ] && ln -s "$REAL_DATA/minecraft" "$SCRATCH/eternal-client/minecraft"
  XDG_DATA_HOME="$SCRATCH" "$BIN" --cpu-bench mesh || echo "cpu-bench training failed, going on" >&2
  # In-game scenes, headless: the harness runs INGAME_TEST_CLIENT as it is.
  # The scenes share the profile of the machine they run on, so no other game
  # should be running while this does.
  INGAME_TEST_NOBUILD=1 INGAME_TEST_CLIENT="$BIN" INGAME_NO_WARMUP=1 \
    env -u DISPLAY WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=gles2 \
    cage -- cargo run -q -p ingame-test -- --version "${PGO_VERSION:-26.4}" --jobs 1 $SCRIPTS || \
    echo "some training scenes failed, going on" >&2
fi

if ls "$RAW"/*.profraw >/dev/null 2>&1; then
  "$PROFDATA" merge -o "$DATA/merged.profdata" "$RAW"/*.profraw
  echo "merged $(ls "$RAW" | wc -l) raw profiles"
  rm -rf "$RAW"
fi
[ -f "$DATA/merged.profdata" ] || { echo "no profile data in $DATA" >&2; exit 1; }

CARGO_TARGET_DIR=target/pgo CARGO_ENCODED_RUSTFLAGS="$(flags "-Cprofile-use=$PWD/$DATA/merged.profdata")" \
  nice -n 10 cargo build --profile pgo -p pomme-client --features "$FEATURES"
echo "PGO client: target/pgo/pgo/pomme-client"
