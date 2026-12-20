#!/usr/bin/env bash
# Build a native Fedora / RHEL / openSUSE .rpm package for the current arch.
# Requires rpmbuild (apt install rpm / dnf install rpm-build).
# Usage: packaging/build-rpm.sh [--no-build]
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
if ! command -v rpmbuild >/dev/null 2>&1; then
  echo "error: rpmbuild not found (install the rpm / rpm-build package)" >&2
  exit 1
fi

case "$(uname -m)" in
  x86_64)        RPM_ARCH=x86_64 ;;
  aarch64|arm64) RPM_ARCH=aarch64 ;;
  *) echo "error: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/rpmbuild"/{BUILD,RPMS,SOURCES,SPECS,SRPMS} "$WORK/src/win-snap-${VERSION}"

SRC="$WORK/src/win-snap-${VERSION}"
install -m 0755 "$BIN" "$SRC/win-snap"
install -m 0644 win-snap.desktop "$SRC/win-snap.desktop"
install -m 0644 packaging/win-snap.svg "$SRC/win-snap.svg"
install -m 0644 packaging/win-snap-autostart.desktop "$SRC/win-snap-autostart.desktop"
install -m 0644 README.md LICENSE CHANGELOG.md "$SRC/"
tar -czf "$WORK/rpmbuild/SOURCES/win-snap-${VERSION}.tar.gz" -C "$WORK/src" "win-snap-${VERSION}"

sed -e "s/@VERSION@/${VERSION}/g" -e "s/@RPM_ARCH@/${RPM_ARCH}/g" \
  packaging/rpm/win-snap.spec.in > "$WORK/rpmbuild/SPECS/win-snap.spec"

rpmbuild -bb --quiet \
  --define "_topdir $WORK/rpmbuild" \
  --define "debug_package %{nil}" \
  --define "_build_id_links none" \
  "$WORK/rpmbuild/SPECS/win-snap.spec" >/dev/null

mkdir -p dist
RPM=$(find "$WORK/rpmbuild/RPMS" -name '*.rpm' | head -n1)
OUT="dist/win-snap-${VERSION}-1.${RPM_ARCH}.rpm"
cp "$RPM" "$OUT"
echo "built $OUT"
