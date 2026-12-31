#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <binary> <x64|arm64> <output.pkg.tar.zst>" >&2
  exit 2
fi

binary=$1
arch_label=$2
output=$3
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
pkgname=dacton-voice-gigaam
pkgdesc="Dacton Voice (GigaAM v4) — локальная офлайн-диктовка"
url="https://github.com/Kiberbunny/dacton-voice"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
if [ -z "$version" ]; then
  echo "Could not read package version from Cargo.toml" >&2
  exit 1
fi

case "$arch_label" in
  x64|x86_64|amd64) arch=x86_64 ;;
  arm64|aarch64) arch=aarch64 ;;
  *) echo "Unsupported architecture: $arch_label" >&2; exit 1 ;;
esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

install -Dm755 "$binary" "$stage/usr/bin/$pkgname"
install -Dm644 "$root/packaging/linux/$pkgname.desktop" "$stage/usr/share/applications/$pkgname.desktop"
install -Dm644 "$root/assets/dacton-voice.png" "$stage/usr/share/icons/hicolor/512x512/apps/$pkgname.png"
install -Dm644 "$root/packaging/linux/dacton-voice-gigaam.appdata.xml" "$stage/usr/share/metainfo/app.dacton.voice.gigaam.appdata.xml"
install -Dm644 "$root/LICENSE" "$stage/usr/share/licenses/$pkgname/LICENSE"
install -Dm644 "$root/THIRD-PARTY.txt" "$stage/usr/share/licenses/$pkgname/THIRD-PARTY.txt"

size=$(find "$stage" -type f -printf '%s\n' | awk '{ total += $1 } END { print total + 0 }')
cat > "$stage/.PKGINFO" <<EOF
pkgname = $pkgname
pkgbase = $pkgname
pkgver = $version-1
pkgdesc = $pkgdesc
url = $url
builddate = $(date +%s)
packager = Kiberbunny <156315376+Kiberbunny@users.noreply.github.com>
size = $size
arch = $arch
license = GPL-3.0-or-later
depend = alsa-lib
depend = dbus
depend = libx11
depend = libxtst
depend = wl-clipboard
depend = libnotify
depend = openssl
EOF

mkdir -p "$(dirname -- "$output")"
tar --owner=0 --group=0 --numeric-owner --sort=name --zstd -cf "$output" -C "$stage" .PKGINFO usr
