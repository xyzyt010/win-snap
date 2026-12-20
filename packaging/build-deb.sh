#!/usr/bin/env bash
# Build a native Debian/Ubuntu/Mint .deb package for the current architecture.
# Usage: packaging/build-deb.sh [--no-build]
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
BIN="target/release/win-snap"

if [[ "${1:-}" != "--no-build" && ! -x "$BIN" ]]; then
  cargo build --release --locked
fi
if [[ ! -x "$BIN" ]]; then
  echo "error: $BIN not found — run cargo build --release --locked first" >&2
  exit 1
fi

case "$(uname -m)" in
  x86_64)        DEB_ARCH=amd64 ;;
  aarch64|arm64) DEB_ARCH=arm64 ;;
  *) echo "error: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps" \
  "$STAGE/usr/share/doc/win-snap" \
  "$STAGE/etc/xdg/autostart"
chmod 0755 "$STAGE" "$STAGE/DEBIAN" "$STAGE/usr" "$STAGE/usr/bin" "$STAGE/usr/share" \
  "$STAGE/usr/share/applications" "$STAGE/usr/share/icons" \
  "$STAGE/usr/share/icons/hicolor" "$STAGE/usr/share/icons/hicolor/scalable" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps" \
  "$STAGE/usr/share/doc" "$STAGE/usr/share/doc/win-snap" \
  "$STAGE/etc" "$STAGE/etc/xdg" "$STAGE/etc/xdg/autostart"

install -m 0755 "$BIN" "$STAGE/usr/bin/win-snap"
install -m 0644 win-snap.desktop \
  "$STAGE/usr/share/applications/win-snap.desktop"
install -m 0644 packaging/win-snap.svg \
  "$STAGE/usr/share/icons/hicolor/scalable/apps/win-snap.svg"
install -m 0644 packaging/win-snap-autostart.desktop \
  "$STAGE/etc/xdg/autostart/win-snap.desktop"
install -m 0644 README.md "$STAGE/usr/share/doc/win-snap/README.md"
install -m 0644 LICENSE "$STAGE/usr/share/doc/win-snap/copyright"
gzip -9nc CHANGELOG.md > "$STAGE/usr/share/doc/win-snap/changelog.Debian.gz"
chmod 0644 "$STAGE/usr/share/doc/win-snap/changelog.Debian.gz"

INSTALLED_SIZE=$(du -sk "$STAGE" | cut -f1)
cat > "$STAGE/DEBIAN/control" <<EOF
Package: win-snap
Version: $VERSION
Section: utils
Priority: optional
Architecture: $DEB_ARCH
Installed-Size: $INSTALLED_SIZE
Maintainer: simplex-ss contributors <noreply@github.com>
Depends: libc6 (>= 2.35), libfontconfig1, libfreetype6, libstdc++6, tesseract-ocr
Recommends: xclip | xsel, wl-clipboard, xdg-desktop-portal
Description: Minimal screenshot widget with local OCR/VLM text copy
 A minimal floating screenshot widget for Linux written in Rust + Slint
 and rendered with Skia. Press Super+Shift+S to open it; capture the whole
 screen, a selected area, a window or a monitor, crop/undo, save or copy
 the image, and run one of four fully local OCR/VLM engines (Tesseract 5
 fast/full, Mirage Cactus VLM, VisionPsy2 490M via llama.cpp) to copy the
 text straight to the clipboard. Models are downloaded on first use.
EOF
chmod 0644 "$STAGE/DEBIAN/control"

mkdir -p dist
OUT="dist/win-snap_${VERSION}_${DEB_ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "built $OUT"
