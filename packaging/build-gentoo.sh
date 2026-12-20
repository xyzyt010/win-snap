#!/usr/bin/env bash
# Build a Gentoo GLEP 78 binary package (.gpkg.tar) for the current arch.
# Requires python3 and zstd (python-zstandard optional).
# Usage: packaging/build-gentoo.sh [--no-build]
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
command -v python3 >/dev/null 2>&1 || { echo "error: python3 not found" >&2; exit 1; }

case "$(uname -m)" in
  x86_64)        GARCH=amd64 ;;
  aarch64|arm64) GARCH=arm64 ;;
  *) echo "error: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
IMG="$WORK/image"
mkdir -p "$IMG/usr/bin" "$IMG/usr/share/applications" \
  "$IMG/usr/share/icons/hicolor/scalable/apps" "$IMG/usr/share/doc/win-snap" \
  "$IMG/etc/xdg/autostart"

install -m 0755 "$BIN" "$IMG/usr/bin/win-snap"
install -m 0644 win-snap.desktop "$IMG/usr/share/applications/win-snap.desktop"
install -m 0644 packaging/win-snap.svg "$IMG/usr/share/icons/hicolor/scalable/apps/win-snap.svg"
install -m 0644 packaging/win-snap-autostart.desktop "$IMG/etc/xdg/autostart/win-snap.desktop"
install -m 0644 README.md LICENSE CHANGELOG.md "$IMG/usr/share/doc/win-snap/"

# Ship the ebuild matching this version.
EBUILD="packaging/gentoo/win-snap-${VERSION}.ebuild"
if [[ ! -f "$EBUILD" ]]; then
  EBUILD=$(ls packaging/gentoo/win-snap-*.ebuild | head -n1)
fi

mkdir -p dist
# The inner gpkg directory is always win-snap-<version> (the Gentoo CPV);
# the release file name carries the architecture so both arches can coexist.
OUT="dist/win-snap-${VERSION}-${GARCH}.gpkg.tar"
python3 packaging/gentoo/make_gpkg.py "$IMG" "$OUT" "$VERSION" "$GARCH" "$EBUILD"
