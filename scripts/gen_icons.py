#!/usr/bin/env python3
"""Generate src/ui/icons.slint from Lucide SVGs in assets/icons/.

Lucide icons are ISC licensed (https://lucide.dev). Every icon becomes a
vector Slint `Path` with a 24x24 viewBox, round caps/joins and a stroke that
scales with `icon-size` (stroke = icon-size / 24 * 2), so the same glyph
stays optically balanced at 14, 16, 18, 20 and 24 px.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICON_DIR = ROOT / "assets" / "icons"
OUT = ROOT / "src" / "ui" / "icons.slint"

# (file name without .svg) -> component name is derived: icons-vertical -> IconEllipsisVertical
ORDER = [
    "x", "ellipsis-vertical", "settings", "monitor", "monitor-up", "square-dashed",
    "app-window", "scan-text", "sparkles", "cpu", "mouse-pointer-2", "timer",
    "camera", "copy", "clipboard-check", "clipboard-copy", "save", "download",
    "trash", "crop", "undo-2", "check", "circle-check", "loader-circle",
    "chevron-down", "chevron-left", "chevron-right", "arrow-left", "folder",
    "folder-open", "file-text", "image", "refresh-cw", "play", "info", "zap",
    "eye", "search", "languages", "maximize-2", "scan", "type", "upload",
]



ARITY = {"M": 2, "m": 2, "L": 2, "l": 2, "H": 1, "h": 1, "V": 1, "v": 1,
         "C": 6, "c": 6, "S": 4, "s": 4, "Q": 4, "q": 4, "T": 2, "t": 2,
         "A": 7, "a": 7, "Z": 0, "z": 0}
NUM_RE = re.compile(r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?")


def normalize_d(d: str) -> str:
    """Expand implicit SVG command repeats so every segment has a letter.

    Slint's path parser does not repeat the previous command for extra
    coordinate pairs (e.g. `M18 6 6 18` or `m6 6 12 12`). Also, each <path>
    starts at the origin, so a leading relative command is emitted in its
    absolute form (coordinates relative to 0,0 are already absolute) while
    its repeated pairs keep the original relative/absolute command.
    """
    tokens = re.findall(r"[A-Za-z]|" + NUM_RE.pattern, d)
    out = []
    i = 0
    at_start = True
    while i < len(tokens):
        t = tokens[i]
        if not t.isalpha():
            i += 1
            continue
        cmd = t
        i += 1
        if cmd in ("Z", "z"):
            out.append("Z")
            at_start = False
            continue
        if cmd not in ARITY:
            continue
        arity = ARITY[cmd]
        first_letter = cmd.upper() if at_start else cmd
        repeat = {"M": "L", "m": "l"}.get(cmd, cmd)
        at_start = False
        first = True
        while i + arity <= len(tokens) and not any(x.isalpha() for x in tokens[i:i + arity]):
            nums = tokens[i:i + arity]
            i += arity
            out.append((first_letter if first else repeat) + " " + " ".join(nums))
            first = False
    return " ".join(out)


def elem_paths(svg: str) -> str:
    """Convert the shapes inside <svg> to one Slint path command string."""
    inner = re.sub(r"^[\s\S]*?<svg[^>]*>", "", svg)
    inner = re.sub(r"</svg>[\s\S]*$", "", inner)
    parts = []
    for m in re.finditer(r"<(path|circle|ellipse|rect|line|polyline|polygon)([^>]*?)/>", inner):
        tag, attrs = m.group(1), m.group(2)

        def a(name):
            mm = re.search(name + r'="([^"]*)"', attrs)
            return mm.group(1) if mm else None

        def f(v):
            return float(v)

        def n(v):
            return f"{round(v, 3):g}"

        if tag == "path":
            parts.append(normalize_d(a("d")))
        elif tag == "circle":
            cx, cy, r = f(a("cx")), f(a("cy")), f(a("r"))
            parts.append(
                f"M {n(cx + r)} {n(cy)} A {n(r)} {n(r)} 0 1 0 {n(cx - r)} {n(cy)} "
                f"A {n(r)} {n(r)} 0 1 0 {n(cx + r)} {n(cy)} Z"
            )
        elif tag == "ellipse":
            cx, cy, rx, ry = f(a("cx")), f(a("cy")), f(a("rx")), f(a("ry"))
            parts.append(
                f"M {n(cx + rx)} {n(cy)} A {n(rx)} {n(ry)} 0 1 0 {n(cx - rx)} {n(cy)} "
                f"A {n(rx)} {n(ry)} 0 1 0 {n(cx + rx)} {n(cy)} Z"
            )
        elif tag == "rect":
            x = f(a("x") or 0)
            y = f(a("y") or 0)
            w = f(a("width"))
            h = f(a("height"))
            rx = a("rx")
            ry = a("ry")
            rx = min(f(rx), w / 2) if rx else 0.0
            ry = min(f(ry), h / 2) if ry else rx
            if rx == 0 and ry == 0:
                parts.append(f"M {n(x)} {n(y)} H {n(x + w)} V {n(y + h)} H {n(x)} Z")
            else:
                parts.append(
                    f"M {n(x + rx)} {n(y)} H {n(x + w - rx)} A {n(rx)} {n(ry)} 0 0 1 {n(x + w)} {n(y + ry)} "
                    f"V {n(y + h - ry)} A {n(rx)} {n(ry)} 0 0 1 {n(x + w - rx)} {n(y + h)} "
                    f"H {n(x + rx)} A {n(rx)} {n(ry)} 0 0 1 {n(x)} {n(y + h - ry)} "
                    f"V {n(y + ry)} A {n(rx)} {n(ry)} 0 0 1 {n(x + rx)} {n(y)} Z"
                )
        elif tag == "line":
            parts.append(f"M {n(f(a('x1')))} {n(f(a('y1')))} L {n(f(a('x2')))} {n(f(a('y2')))}")
        else:
            pts = [float(v) for v in re.split(r"[\s,]+", a("points").strip()) if v]
            d = " ".join(("M" if i == 0 else "L") + f" {n(pts[i])} {n(pts[i + 1])}" for i in range(0, len(pts), 2))
            if tag == "polygon":
                d += " Z"
            parts.append(d)
    return " ".join(p for p in parts if p)


def pascal(name: str) -> str:
    return "".join(s[:1].upper() + s[1:] for s in name.split("-"))


def main() -> int:
    out = [
        "// Generated from Lucide icons (ISC License, https://lucide.dev) by scripts/gen_icons.py — do not edit by hand.",
        "// Vector Path icons on a 24x24 viewBox. The stroke width scales with `icon-size`",
        "// (2px at 24px, 1.67px at 20px, 1.33px at 16px) so every size looks balanced.",
        "",
    ]
    missing = []
    for name in ORDER:
        f = ICON_DIR / f"{name}.svg"
        if not f.exists():
            missing.append(name)
            continue
        d = elem_paths(f.read_text())
        if not d.strip():
            missing.append(name + " (empty)")
            continue
        comp = "Icon" + pascal(name)
        d_esc = d.replace('"', '\\"')
        out.append(
            f"""export component {comp} inherits Path {{
    in property <color> stroke-color: #C9CDD2;
    in property <length> icon-size: 20px;
    width: icon-size;
    height: icon-size;
    preferred-width: icon-size;
    preferred-height: icon-size;
    stroke: stroke-color;
    stroke-width: (icon-size / 24px) * 2px;
    stroke-line-cap: round;
    stroke-line-join: round;
    viewbox-width: 24;
    viewbox-height: 24;
    fit: contain;
    horizontal-stretch: 0;
    vertical-stretch: 0;
    commands: "{d_esc}";
}}

"""
        )
    OUT.write_text("\n".join(x.rstrip("\n") for x in out) + "\n")
    print(f"wrote {OUT} ({len(ORDER) - len(missing)} icons)")
    if missing:
        print("missing:", ", ".join(missing), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
