#!/bin/bash
# Packs the Linux launcher for players, from a launcher binary built for an
# old glibc (tools/eternal-release.sh builds it with zig, glibc 2.31), into
#   <out>/eternal-client_<version>_amd64.deb        Debian, Ubuntu, Mint, Pop!_OS
#   <out>/eternal-client-<version>-1.x86_64.rpm     Fedora, openSUSE, RHEL-likes
#   <out>/eternal-client-linux-x64.tar.gz           any other distro: install.sh
# Each installs the launcher as `eternal-client` with a menu entry and icon.
# The launcher downloads the game from the newest release and keeps it
# current; the game and its data live in ~/.local/share/eternal-client.
#
#   tools/linux/package.sh <version> <launcher-binary> [out-dir]
#
# Needs: ar, tar, gzip, xz, rpmbuild (on Debian-likes: `apt install rpm`).
set -euo pipefail

version=${1:?usage: tools/linux/package.sh <version> <launcher-binary> [out-dir]}
launcher=${2:?usage: tools/linux/package.sh <version> <launcher-binary> [out-dir]}
repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
out=${3:-$repo/target/linux}
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir -p "$out"
desktop="$repo/packaging/eternal/eternal-client.desktop"
icon="$repo/packaging/eternal/eternal-client.svg"
summary="Launcher for Eternal Client, a fast Minecraft: Java Edition client"
# Linked at build time (the launcher's GPUI window, keyring) or loaded when
# the game starts (Vulkan). Everything else is in glibc.
deb_depends="libc6 (>= 2.30), libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libdbus-1-3, libudev1, libvulkan1"

# The tree every package installs: /usr/bin, the menu entry, the icon.
root="$work/root"
install -Dm755 "$launcher" "$root/usr/bin/eternal-client"
install -Dm644 "$desktop" "$root/usr/share/applications/eternal-client.desktop"
install -Dm644 "$icon" "$root/usr/share/icons/hicolor/scalable/apps/eternal-client.svg"
install -Dm644 "$repo/LICENSE" "$root/usr/share/licenses/eternal-client/LICENSE"

echo "== .deb"
deb="$work/deb"
# Debian's place for the license: a machine-readable copyright file.
install -d "$root/usr/share/doc/eternal-client"
cat >"$root/usr/share/doc/eternal-client/copyright" <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Eternal Client
Source: https://repository.eterneon.net/eterneon/Eternal-Client

Files: *
Copyright: Eterneon and Eternal Client's contributors
License: GPL-3.0-or-later
 On Debian systems, the full text is in /usr/share/common-licenses/GPL-3.
EOF
mkdir -p "$deb/control"
size=$(du -sk "$root" | cut -f1)
cat >"$deb/control/control" <<EOF
Package: eternal-client
Version: $version
Architecture: amd64
Maintainer: Eterneon
Installed-Size: $size
Depends: $deb_depends
Section: games
Priority: optional
Homepage: https://repository.eterneon.net/eterneon/Eternal-Client
Description: $summary
 Installs, updates and starts Eternal Client, a Minecraft: Java Edition
 client written in Rust on Vulkan. Needs a Vulkan driver (Mesa or NVIDIA).
EOF
(cd "$root" && find . -type f -printf '%P\n' | sort | xargs md5sum) >"$deb/control/md5sums"
echo "2.0" >"$deb/debian-binary"
tar --owner=0 --group=0 -C "$deb/control" -czf "$deb/control.tar.gz" ./control ./md5sums
tar --owner=0 --group=0 -C "$root" -cJf "$deb/data.tar.xz" ./usr
debfile="$out/eternal-client_${version}_amd64.deb"
rm -f "$debfile"
(cd "$deb" && ar rc "$debfile" debian-binary control.tar.gz data.tar.xz)

echo "== .rpm"
rpmtop="$work/rpm"
mkdir -p "$rpmtop"/{BUILD,RPMS,SPECS,SOURCES,SRPMS}
cat >"$rpmtop/SPECS/eternal-client.spec" <<EOF
Name: eternal-client
Version: $version
Release: 1
Summary: $summary
License: GPL-3.0-or-later
URL: https://repository.eterneon.net/eterneon/Eternal-Client
BuildArch: x86_64
# The game the launcher downloads needs these; rpm only sees the launcher.
Requires: libvulkan.so.1()(64bit)
Requires: libudev.so.1()(64bit)

%description
Installs, updates and starts Eternal Client, a Minecraft: Java Edition
client written in Rust on Vulkan. Needs a Vulkan driver (Mesa or NVIDIA).

%install
cp -a $root/. %{buildroot}/

%changelog
* $(LC_ALL=C date -u '+%a %b %d %Y') Eterneon - $version-1
- Eternal Client $version

%files
/usr/bin/eternal-client
/usr/share/applications/eternal-client.desktop
/usr/share/icons/hicolor/scalable/apps/eternal-client.svg
%license /usr/share/licenses/eternal-client/LICENSE
/usr/share/doc/eternal-client/copyright
EOF
rpmbuild -bb --quiet --define "_topdir $rpmtop" --define "debug_package %{nil}" \
    --define "__strip /bin/true" "$rpmtop/SPECS/eternal-client.spec"
cp "$rpmtop"/RPMS/x86_64/eternal-client-"$version"-1.x86_64.rpm "$out/"

echo "== .tar.gz"
tgz="$work/tgz/eternal-client"
mkdir -p "$tgz"
install -m755 "$launcher" "$tgz/eternal-client"
install -m644 "$desktop" "$icon" "$repo/LICENSE" "$tgz/"
cat >"$tgz/install.sh" <<'EOF'
#!/bin/sh
# Installs Eternal Client's launcher for this user (no root needed):
#   ~/.local/bin/eternal-client, a menu entry and its icon.
# ./install.sh --uninstall removes them (your game data stays in
# ~/.local/share/eternal-client).
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin/eternal-client" "$apps/eternal-client.desktop" "$icons/eternal-client.svg"
    echo "Removed Eternal Client's launcher."
    exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m755 "$here/eternal-client" "$bin/eternal-client"
install -m644 "$here/eternal-client.svg" "$icons/eternal-client.svg"
# The path quoted as the desktop entry spec asks, so a home folder with
# spaces, quotes or & still launches (sed broke on | and &).
EXEC_PATH="$bin/eternal-client" awk 'BEGIN {
        p = ENVIRON["EXEC_PATH"]; q = ""
        for (i = 1; i <= length(p); i++) {
            c = substr(p, i, 1)
            if (c == "\"" || c == "`" || c == "$" || c == "\\") q = q "\\"
            q = q c
        }
    }
    /^Exec=eternal-client/ { sub(/^Exec=eternal-client/, ""); print "Exec=\"" q "\"" $0; next }
    { print }' "$here/eternal-client.desktop" >"$apps/eternal-client.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$(dirname "$(dirname "$icons")")" || true
# What the launcher and the game it downloads need besides glibc; desktop
# distros have them, minimal installs may not.
missing=""
for lib in libxcb.so.1 libxkbcommon.so.0 libxkbcommon-x11.so.0 libdbus-1.so.3 libudev.so.1 libvulkan.so.1; do
    found=""
    for d in /lib64 /usr/lib64 /lib /usr/lib /lib/x86_64-linux-gnu /usr/lib/x86_64-linux-gnu; do
        [ -e "$d/$lib" ] && found=1 && break
    done
    [ -n "$found" ] || missing="$missing $lib"
done
echo "Installed. Open Eternal Client from your app menu, or run $bin/eternal-client"
if [ -n "$missing" ]; then
    echo "Missing libraries:$missing"
    echo "Install them with your package manager (xkbcommon, libxcb, dbus, udev or"
    echo "eudev, and the Vulkan loader), e.g. on Arch:"
    echo "  pacman -S libxkbcommon-x11 libxcb dbus systemd-libs vulkan-icd-loader"
fi
EOF
chmod 755 "$tgz/install.sh"
cat >"$tgz/README.txt" <<EOF
Eternal Client $version launcher for Linux (x86_64)

Run ./install.sh, then open Eternal Client from your app menu. The launcher
downloads the game and keeps it up to date. Needs a Vulkan driver (Mesa on
AMD and Intel, or NVIDIA's driver), glibc 2.30 or newer, and libxcb,
libxkbcommon(-x11), dbus, udev (or eudev) and the Vulkan loader; desktop
distros have them, and install.sh names any that are missing.

You can also run ./eternal-client from this folder without installing.
EOF
tar --owner=0 --group=0 -C "$work/tgz" -czf "$out/eternal-client-linux-x64.tar.gz" eternal-client

ls -la "$debfile" "$out/eternal-client-$version-1.x86_64.rpm" "$out/eternal-client-linux-x64.tar.gz"
