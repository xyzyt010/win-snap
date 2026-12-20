#!/usr/bin/env python3
"""Create a Gentoo GLEP 78 binary package (.gpkg.tar) from a staged image.

Usage: make_gpkg.py <image_root> <out.gpkg.tar> <version> <arch> <ebuild_file>

Layout (GLEP 78):
  <basename>/gpkg-1
  <basename>/metadata.tar.zst    (metadata/<key> entries = VDB metadata)
  <basename>/image.tar.zst       (image/<filesystem tree>)
  <basename>/Manifest            (DATA <name> <size> BLAKE2B <hex> SHA512 <hex>)
"""
import hashlib
import io
import os
import sys
import tarfile
import time



def add_bytes(tar: tarfile.TarFile, name: str, data: bytes, mode: int = 0o644, mtime: float = 0) -> None:
    ti = tarfile.TarInfo(name)
    ti.size = len(data)
    ti.mode = mode
    ti.mtime = mtime
    ti.uid = 0
    ti.gid = 0
    ti.uname = "root"
    ti.gname = "root"
    tar.addfile(ti, io.BytesIO(data))


def zstd_compress(data: bytes) -> bytes:
    try:
        import zstandard

        return zstandard.ZstdCompressor(level=10).compress(data)
    except ImportError:
        pass
    import subprocess

    return subprocess.run(["zstd", "-q", "-T0", "-10", "-c"], input=data, stdout=subprocess.PIPE, check=True).stdout


def make_inner_tar(prefix: str, root: str, files: dict[str, bytes] | None = None) -> bytes:
    buf = io.BytesIO()
    now = int(time.time())
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        if files is not None:
            for name, data in files.items():
                add_bytes(tar, f"{prefix}/{name}", data, mtime=now)
        else:
            for dirpath, dirnames, filenames in os.walk(root):
                dirnames.sort()
                filenames.sort()
                rel_dir = os.path.relpath(dirpath, root)
                for d in dirnames:
                    full = os.path.join(dirpath, d)
                    rel = os.path.normpath(os.path.join(prefix, rel_dir, d))
                    ti = tar.gettarinfo(full, arcname=rel)
                    ti.uid = ti.gid = 0
                    ti.uname = ti.gname = "root"
                    ti.mtime = now
                    tar.addfile(ti)
                for f in filenames:
                    full = os.path.join(dirpath, f)
                    rel = os.path.normpath(os.path.join(prefix, rel_dir, f))
                    ti = tar.gettarinfo(full, arcname=rel)
                    ti.uid = ti.gid = 0
                    ti.uname = ti.gname = "root"
                    ti.mtime = now
                    if ti.isreg():
                        with open(full, "rb") as fh:
                            tar.addfile(ti, fh)
                    else:
                        tar.addfile(ti)
    return buf.getvalue()


def contents_of(root: str) -> str:
    lines = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        filenames.sort()
        rel_dir = os.path.relpath(dirpath, root)
        if rel_dir != ".":
            lines.append(f"dir /{rel_dir}")
        for f in filenames:
            full = os.path.join(dirpath, f)
            rel = os.path.normpath(os.path.join(rel_dir, f)).lstrip("./")
            if os.path.islink(full):
                lines.append(f"sym /{rel} -> {os.readlink(full)}")
            else:
                with open(full, "rb") as fh:
                    md5 = hashlib.md5(fh.read()).hexdigest()
                lines.append(f"obj /{rel} {md5}")
    return "\n".join(lines) + "\n"


def main() -> int:
    if len(sys.argv) != 6:
        print(__doc__, file=sys.stderr)
        return 2
    image_root, out_path, version, garch, ebuild_path = sys.argv[1:]
    gentoo_arch = {"amd64": "amd64", "arm64": "arm64", "x86_64": "amd64", "aarch64": "arm64"}.get(garch, garch)
    basename = f"win-snap-{version}"
    now = int(time.time())
    ebuild = open(ebuild_path, "r", encoding="utf-8").read()

    contents = contents_of(image_root)
    env_bz2 = b""
    try:
        import bz2

        env_bz2 = bz2.compress(b"")
    except Exception:
        pass
    size_bytes = 0
    for dp, _, fns in os.walk(image_root):
        for f in fns:
            p = os.path.join(dp, f)
            if not os.path.islink(p):
                size_bytes += os.path.getsize(p)

    rdepend = (
        "media-libs/fontconfig media-libs/freetype media-libs/libpng media-libs/brotli "
        "app-arch/bzip2 sys-libs/zlib dev-libs/expat"
    )
    metadata = {
        "CATEGORY": "app-misc\n",
        "PF": basename + "\n",
        "DESCRIPTION": "Minimal screenshot widget with local OCR/VLM text copy\n",
        "HOMEPAGE": "https://github.com/xyzyt010/win-snap\n",
        "LICENSE": "MIT\n",
        "SLOT": "0\n",
        "EAPI": "8\n",
        "DEPEND": rdepend + "\n",
        "RDEPEND": rdepend + "\n",
        "PDEPEND": "app-text/tesseract\n",
        "BDEPEND": "\n",
        "IUSE": "\n",
        "KEYWORDS": f"~{gentoo_arch}\n",
        "SRC_URI": "\n",
        "PROPERTIES": "\n",
        "RESTRICT": "\n",
        "DEFINED_PHASES": "-\n",
        "INHERITED": "\n",
        "BUILD_TIME": f"{now}\n",
        "SIZE": f"{size_bytes}\n",
        "repository": "win-snap\n",
        "CONTENTS": contents,
        "environment.bz2": env_bz2,
        f"{basename}.ebuild": ebuild,
    }
    meta_tar = make_inner_tar("metadata", "", {k: v.encode() if isinstance(v, str) else v for k, v in metadata.items()})
    meta_zst = zstd_compress(meta_tar)
    img_tar = make_inner_tar("image", image_root)
    img_zst = zstd_compress(img_tar)

    def checksum_line(name: str, data: bytes) -> str:
        return (
            f"DATA {name} {len(data)} "
            f"BLAKE2B {hashlib.blake2b(data).hexdigest()} "
            f"SHA512 {hashlib.sha512(data).hexdigest()}\n"
        )

    manifest = (
        checksum_line("gpkg-1", b"")
        + checksum_line("metadata.tar.zst", meta_zst)
        + checksum_line("image.tar.zst", img_zst)
    ).encode()

    with tarfile.open(out_path, mode="w", format=tarfile.GNU_FORMAT) as outer:
        add_bytes(outer, f"{basename}/gpkg-1", b"", mode=0o644, mtime=now)
        add_bytes(outer, f"{basename}/metadata.tar.zst", meta_zst, mode=0o644, mtime=now)
        add_bytes(outer, f"{basename}/image.tar.zst", img_zst, mode=0o644, mtime=now)
        add_bytes(outer, f"{basename}/Manifest", manifest, mode=0o644, mtime=now)
    print(f"built {out_path} ({os.path.getsize(out_path)} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
