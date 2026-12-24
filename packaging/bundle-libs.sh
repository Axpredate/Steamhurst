#!/bin/sh
# Copies the keyboard libraries the window needs into DEST, from Ubuntu 22.04 packages.
set -eu
DEST="$1"
ARCH="${ARCH_DEB:-arm64}"
MIRROR="${MIRROR:-http://ports.ubuntu.com/ubuntu-ports}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "$MIRROR/dists/jammy/main/binary-$ARCH/Packages.gz" | gunzip > "$tmp/Packages"
mkdir -p "$DEST" "$tmp/root"
for pkg in libxkbcommon-x11-0 libxkbcommon0 libxcb-xkb1; do
  file=$(awk -v p="$pkg" '$1=="Package:"{f=($2==p)} f&&$1=="Filename:"{print $2; exit}' "$tmp/Packages")
  test -n "$file"
  curl -fsSL -o "$tmp/$pkg.deb" "$MIRROR/$file"
  dpkg-deb -x "$tmp/$pkg.deb" "$tmp/root"
done
find "$tmp/root" -name 'lib*.so*' -exec cp -P {} "$DEST/" \;
test -e "$DEST/libxkbcommon-x11.so.0"
