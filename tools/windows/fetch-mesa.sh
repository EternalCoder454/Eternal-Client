#!/bin/bash
# Stages Mesa's Windows Vulkan drivers for the game's release zip:
#   <out>/vulkan_dzn.dll, dzn_icd.x86_64.json   Dozen, Vulkan over Direct3D 12
#   <out>/vulkan_lvp.dll, lvp_icd.x86_64.json   lavapipe, Vulkan on the CPU
#   <out>/dxil.dll                              signs Dozen's shaders
# The game tries them only when the system's Vulkan fails (Windows Sandbox,
# Remote Desktop, virtual machines); see `fallback_drivers` in
# eternal-rhi/src/vulkan/context.rs.
#
# From mesa-dist-win's prebuilt release (MIT; dxil.dll is Microsoft's
# redistributable DirectX Shader Compiler library), pinned by checksum and
# kept in CACHE between runs. Needs 7z.
#
# usage: fetch-mesa.sh <out>
set -euo pipefail
out=${1:?usage: fetch-mesa.sh <out>}
version=26.3.1
archive=mesa3d-$version-release-msvc.7z
sha256=64e84cf13d67dd354640bf443ed0445e6a83afd06a5729f0750b3744d633b3f1
cache=${CACHE:-$HOME/.cache/eternal-dev/mesa-win/download}
files=(dzn_icd.x86_64.json vulkan_dzn.dll lvp_icd.x86_64.json vulkan_lvp.dll dxil.dll)

mkdir -p "$cache" "$out"
if [ ! -f "$cache/$archive" ]; then
    curl -fsSL -o "$cache/$archive.part" \
        "https://github.com/pal1000/mesa-dist-win/releases/download/$version/$archive"
    mv "$cache/$archive.part" "$cache/$archive"
fi
echo "$sha256  $cache/$archive" | sha256sum -c --quiet -
7z e -y -o"$out" "$cache/$archive" "${files[@]/#/x64/}" >/dev/null
printf '%s\n' \
    "vulkan_dzn.dll and vulkan_lvp.dll: Mesa $version (MIT licence)," \
    "https://mesa3d.org, built by https://github.com/pal1000/mesa-dist-win." \
    "dxil.dll: Microsoft DirectX Shader Compiler, redistributable." \
    "Eternal Client uses them only when Windows has no working Vulkan driver." \
    >"$out/MESA-NOTICE.txt"
