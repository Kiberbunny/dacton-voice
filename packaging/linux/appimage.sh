#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <binary> <output.AppImage>" >&2
  exit 2
fi

binary=$1
output=$2
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
appdir=$(mktemp -d)
trap 'rm -rf "$appdir"' EXIT
chmod 755 "$appdir"

install -Dm755 "$binary" "$appdir/usr/bin/dacton-voice-gigaam"
install -Dm644 "$root/packaging/linux/dacton-voice-gigaam.desktop" "$appdir/dacton-voice-gigaam.desktop"
install -Dm644 "$root/packaging/linux/dacton-voice-gigaam.desktop" "$appdir/usr/share/applications/dacton-voice-gigaam.desktop"
install -Dm644 "$root/assets/dacton-voice.png" "$appdir/dacton-voice-gigaam.png"
install -Dm644 "$root/assets/dacton-voice.png" "$appdir/usr/share/icons/hicolor/512x512/apps/dacton-voice-gigaam.png"
install -Dm644 "$root/packaging/linux/dacton-voice-gigaam.appdata.xml" "$appdir/usr/share/metainfo/app.dacton.voice.gigaam.appdata.xml"

cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/dacton-voice-gigaam" "$@"
EOF
chmod +x "$appdir/AppRun"

case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) echo "Unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

tool=${APPIMAGETOOL:-appimagetool}
mkdir -p "$(dirname -- "$output")"
ARCH="$arch" APPIMAGE_EXTRACT_AND_RUN=1 "$tool" "$appdir" "$output"
