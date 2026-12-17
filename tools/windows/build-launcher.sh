#!/bin/bash
# Builds Eternal Client's Windows installer from Linux:
#   <out>/EternalClient-Setup.msi
# The launcher (eternal-launcher) cross-built for x86_64-pc-windows-gnu, in
# an MSI with Start Menu and Desktop shortcuts. The launcher downloads the
# game from the newest release on the Eterneon server and keeps it current.
#
#   tools/windows/build-launcher.sh <version> [out-dir]     e.g. 0.2.0
#
# Needs, besides Rust and cargo-zigbuild:
#   ZIG       zig (default ~/.cache/eternal-dev/zig-x86_64-linux-0.17.1/zig)
#   TOOLS     a folder with Fedora's msitools, libmsi1, libgcab1,
#             vkd3d-compiler, libvkd3d-shader and mingw64-binutils unpacked
#             (rpm2cpio) into TOOLS/root; default ~/.cache/eternal-dev/msitools.
#             On a distro where they install normally, they're found on PATH.
#
# GPUI draws the launcher with Direct3D 11 on Windows and embeds its shaders
# compiled; Microsoft's fxc only runs on Windows, so vkd3d-compiler builds
# them here. vkd3d can't emit SV_ClipDistance, so the two sprite shaders get
# it as a varying and clip in the pixel shader instead, which draws the same.
set -euo pipefail

version=${1:?usage: tools/windows/build-launcher.sh <version> [out-dir]}
repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
out=${2:-$repo/target/windows}
zig=${ZIG:-$HOME/.cache/eternal-dev/zig-x86_64-linux-0.17.1/zig}
tools=${TOOLS:-$HOME/.cache/eternal-dev/msitools}
here="$repo/tools/windows"
work="$repo/eternal-launcher/target/windows-package"
mkdir -p "$out" "$work/shaders"

tool() {
    if [ -x "$tools/root/usr/bin/$1" ]; then echo "$tools/root/usr/bin/$1"
    else command -v "$1" || { echo "Missing $1" >&2; exit 1; }; fi
}
export LD_LIBRARY_PATH="$tools/root/usr/lib64${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
vkd3d=$(tool vkd3d-compiler)
wixl=$(tool wixl)
windres_bin=$(tool x86_64-w64-mingw32-windres)

echo "== GPUI's Direct3D shaders"
hlsl=$(ls -d "$HOME"/.cargo/registry/src/*/gpui_renderer_d3d11-*/src/shaders.hlsl | tail -1)
python3 - "$hlsl" "$work/shaders/shaders.hlsl" <<'EOF'
import sys
s = open(sys.argv[1]).read()
def rep(a, b):
    global s
    assert s.count(a) == 1, a
    s = s.replace(a, b)
rep("    float4 clip_distance: SV_ClipDistance;\n};\n\nStructuredBuffer<MonochromeSprite>",
    "    float4 clip_distance: TEXCOORD7;\n};\n\nStructuredBuffer<MonochromeSprite>")
for f in ("float4 monochrome_sprite_fragment(MonochromeSpriteFragmentInput input): SV_Target {\n",
          "SubpixelSpriteFragmentOutput subpixel_sprite_fragment(MonochromeSpriteFragmentInput input) {\n"):
    rep(f, f + "    clip(input.clip_distance);\n")
open(sys.argv[2], "w").write(s)
EOF
for module in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
    for stage in "vertex vs" "fragment ps"; do
        set -- $stage
        "$vkd3d" -x hlsl -b dxbc-tpf -p "${2}_4_1" -e "${module}_$1" \
            -o "$work/shaders/${module}_$2.cso" "$work/shaders/shaders.hlsl"
    done
done

echo "== The launcher for Windows"
cat >"$work/windres" <<EOF
#!/bin/sh
exec "$windres_bin" --preprocessor="$zig" --preprocessor-arg=cc --preprocessor-arg=-E \
    --preprocessor-arg=-xc --preprocessor-arg=-DRC_INVOKED \
    --preprocessor-arg=-target --preprocessor-arg=x86_64-windows-gnu "\$@"
EOF
chmod +x "$work/windres"
export PATH="$(dirname "$zig"):$PATH"
export GPUI_SHADERS_DIR="$work/shaders"
export RC_x86_64_pc_windows_gnu="$work/windres"
export CFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
export CXXFLAGS_x86_64_pc_windows_gnu="-Wno-error=date-time -Wno-date-time"
# Under a memory cap: running out kills the build, not the desktop. As the
# game's release build: what's free less 2 GB, 8 to 10 GB, a job a GB.
gb=${BUILD_MEM_MAX:-}; gb=${gb%G}
if [ -z "$gb" ]; then
    gb=$(( $(awk '/MemAvailable/ {print int($2 / 1048576)}' /proc/meminfo) - 2 ))
    [ "$gb" -gt 10 ] && gb=10
    [ "$gb" -lt 8 ] && gb=8
fi
jobs=${CARGO_BUILD_JOBS:-$(( gb - 2 ))}
[ "$jobs" -gt 8 ] && jobs=8
[ "$jobs" -lt 2 ] && jobs=2
cap=()
command -v systemd-run >/dev/null && cap=(systemd-run --user --scope -q \
    -p MemoryMax="${gb}G" -p MemorySwapMax=0)
(cd "$repo/eternal-launcher" && CARGO_TARGET_DIR="$repo/eternal-launcher/target" \
    CARGO_BUILD_JOBS=$jobs "${cap[@]}" cargo zigbuild --release --target x86_64-pc-windows-gnu)
exe="$repo/eternal-launcher/target/x86_64-pc-windows-gnu/release/eternal-launcher.exe"

echo "== The installer"
msi="$out/EternalClient-Setup.msi"
"$wixl" -a x64 -D Version="$version" -D Exe="$exe" -D Icon="$here/eternal-icon.ico" \
    -o "$msi" "$here/eternal-client.wxs"
ls -la "$msi"
