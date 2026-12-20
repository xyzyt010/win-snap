#!/usr/bin/env bash
# Build a portable .AppImage for the current architecture.
# Bundles the win-snap binary, its non-glibc shared libraries, and (when
# available) the Tesseract engine + its libraries so OCR works out of the box.
# Usage: packaging/build-appimage.sh [--no-build]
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
  x86_64)        APP_ARCH=x86_64 ;;
  aarch64|arm64) APP_ARCH=aarch64 ;;
  *) echo "error: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
APPDIR="$WORK/WinSnap.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "$BIN" "$APPDIR/usr/bin/win-snap"
install -m 0644 win-snap.desktop "$APPDIR/win-snap.desktop"
install -m 0644 win-snap.desktop \
  "$APPDIR/usr/share/applications/win-snap.desktop"
install -m 0644 packaging/win-snap.svg "$APPDIR/win-snap.svg"
install -m 0644 packaging/win-snap.svg \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps/win-snap.svg"
# appimagetool wants a PNG icon for the AppImage root/.DirIcon.
if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 256 -h 256 packaging/win-snap.svg -o "$APPDIR/win-snap.png"
  rm -f "$APPDIR/win-snap.svg"
  ln -sf win-snap.png "$APPDIR/.DirIcon"
else
  ln -sf win-snap.svg "$APPDIR/.DirIcon"
fi

# Copy a binary's shared-library dependencies into usr/lib, skipping glibc
# core libraries that must always come from the host.
bundle_libs() {
  local binary="$1"
  ldd "$binary" 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i ~ /^\//) print $i}' | while read -r lib; do
    local base; base=$(basename "$lib")
    case "$base" in
      libc.so.*|libm.so.*|libpthread.so.*|libdl.so.*|librt.so.*|libresolv.so.*|ld-linux*) continue ;;
    esac
    local real; real=$(readlink -f "$lib")
    [ -f "$real" ] || continue
    if [ ! -e "$APPDIR/usr/lib/$base" ]; then
      cp -L "$real" "$APPDIR/usr/lib/$base"
    fi
    # Also keep the SONAME path if it differs.
    if [ "$(basename "$real")" != "$base" ] && [ ! -e "$APPDIR/usr/lib/$(basename "$real")" ]; then
      cp -L "$real" "$APPDIR/usr/lib/$(basename "$real")"
    fi
  done
}
bundle_libs "$BIN"

# Tesseract engine (used by the two Tesseract OCR models).
TESS_BIN=$(command -v tesseract || true)
if [ -n "$TESS_BIN" ]; then
  install -m 0755 "$(readlink -f "$TESS_BIN")" "$APPDIR/usr/bin/tesseract"
  bundle_libs "$TESS_BIN"
  echo "bundled tesseract $(tesseract --version 2>&1 | head -n1 | awk '{print $2}')"
else
  echo "warning: tesseract not found on build host; AppImage will use system tesseract-ocr" >&2
fi

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/usr/bin/win-snap" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

CACHE="packaging/.cache"
TOOL="$CACHE/appimagetool-${APP_ARCH}.AppImage"
if [[ ! -x "$TOOL" ]]; then
  mkdir -p "$CACHE"
  URL="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${APP_ARCH}.AppImage"
  echo "==> downloading appimagetool (${APP_ARCH})"
  curl -fsSL --retry 3 -o "$TOOL" "$URL"
  chmod +x "$TOOL"
fi

mkdir -p dist
OUT="dist/win-snap-${VERSION}-${APP_ARCH}.AppImage"
rm -f "$OUT"
# APPIMAGE_EXTRACT_AND_RUN allows appimagetool to work without FUSE (containers/CI).
ARCH="$APP_ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" "$APPDIR" "$OUT" >/dev/null
chmod +x "$OUT"
echo "built $OUT"
