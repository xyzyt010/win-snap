#!/usr/bin/env bash
# Build all release artifacts for the current architecture:
#   dist/win-snap_<ver>_<deb-arch>.deb
#   dist/win-snap-<ver>-1.<rpm-arch>.rpm
#   dist/win-snap-<ver>-1-<arch>.pkg.tar.zst
#   dist/win-snap-<ver>.gpkg.tar
#   dist/win-snap-<ver>-<arch>.AppImage
#   dist/win-snap-<ver>-linux-<arch>.tar.gz
# plus dist/SHA256SUMS.
# Usage: packaging/build-release.sh [--no-build]
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
ARCH=$(uname -m)
if [[ "${1:-}" != "--no-build" ]]; then
  cargo build --release --locked
fi

packaging/build-deb.sh --no-build
packaging/build-appimage.sh --no-build
packaging/build-rpm.sh --no-build
packaging/build-arch.sh --no-build
packaging/build-gentoo.sh --no-build

STAGE="win-snap-${VERSION}-linux-${ARCH}"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/$STAGE"
install -m 0755 target/release/win-snap "$WORK/$STAGE/win-snap"
install -m 0644 win-snap.desktop "$WORK/$STAGE/"
install -m 0644 packaging/win-snap.svg "$WORK/$STAGE/"
install -m 0644 README.md LICENSE CHANGELOG.md "$WORK/$STAGE/"
tar -czf "dist/${STAGE}.tar.gz" -C "$WORK" "$STAGE"

( cd dist && rm -f SHA256SUMS && sha256sum win-snap* > SHA256SUMS )
ls -lh dist
