"""Write the launcher's Kenney crosshair shapes from the Kenney Crosshair Pack (CC0, kenney.nl).

Reads the pack's Vector/Light/*.svg (filled paths of absolute M, L and Q commands in a 64 x 64 view box), turns each
quadratic curve into 8 straight segments, and writes one text file: per shape its name, its family and its polygons in
64-unit coordinates, y down. The launcher fills the polygons even-odd at each sight's own pixel size.

Families, by this tool's own rule: a shape whose longest side is at most 24 of 64 is DOTS; else any curve makes it
RINGS; else any slanted edge makes it CHEVRONS; else LINES.

By default it writes the repository's assets/crosshairs/kenney-shapes.txt, which the launcher keeps built in (a
shapes.txt in addons/crosshairs/kenney takes its place when present).

    python3 -I tools/kenney_shapes.py --pack ~/Downloads/kenney_crosshair-pack
"""

import argparse
from pathlib import Path
import re

SEGMENTS = 8
DOT_SIDE = 24.0
OUT = str(Path(__file__).resolve().parent.parent / "assets" / "crosshairs" / "kenney-shapes.txt")
TOKEN = re.compile(r"[MLQmlq]|-?\d*\.?\d+(?:[eE][-+]?\d+)?")
PATH = re.compile(r'<path[^>]*\sd="([^"]*)"')


def parse_path(d):
    """The polygons of one path's `d` (one per subpath, the closing point left out) and whether it had a curve"""
    polys, curved = [], False
    cmd, nums, cur = None, [], None

    def flush():
        nonlocal cur
        if cur and len(cur) > 1 and cur[-1] == cur[0]:
            cur.pop()
        if cur and len(cur) >= 3:
            polys.append(cur)
        cur = None

    def run(c, args):
        nonlocal cur, curved
        if c == "M":
            for i in range(0, len(args) - 1, 2):
                if i == 0:
                    flush()
                    cur = [(args[0], args[1])]
                else:
                    cur.append((args[i], args[i + 1]))
        elif c == "L":
            for i in range(0, len(args) - 1, 2):
                cur.append((args[i], args[i + 1]))
        elif c == "Q":
            curved = True
            for i in range(0, len(args) - 3, 4):
                x0, y0 = cur[-1]
                cx, cy, x1, y1 = args[i:i + 4]
                for k in range(1, SEGMENTS + 1):
                    t = k / SEGMENTS
                    a, b, c2 = (1 - t) ** 2, 2 * (1 - t) * t, t * t
                    cur.append((a * x0 + b * cx + c2 * x1, a * y0 + b * cy + c2 * y1))

    for tok in TOKEN.findall(d):
        if tok.isalpha():
            if tok.islower():
                raise ValueError(f"relative command {tok!r}: the pack's paths are absolute")
            if cmd:
                run(cmd, nums)
            cmd, nums = tok, []
        else:
            nums.append(float(tok))
    if cmd:
        run(cmd, nums)
    flush()
    return polys, curved


def read_svg(path):
    """Every path of one SVG file as polygons, and whether any had a curve"""
    polys, curved = [], False
    for d in PATH.findall(Path(path).read_text()):
        p, c = parse_path(d)
        polys += p
        curved = curved or c
    return polys, curved


def family(polys, curved):
    xs = [x for p in polys for x, _ in p]
    ys = [y for p in polys for _, y in p]
    if max(max(xs) - min(xs), max(ys) - min(ys)) <= DOT_SIDE:
        return "DOTS"
    if curved:
        return "RINGS"
    for p in polys:
        for (x0, y0), (x1, y1) in zip(p, p[1:] + p[:1]):
            if abs(x1 - x0) > 1e-6 and abs(y1 - y0) > 1e-6:
                return "CHEVRONS"
    return "LINES"


def num(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


def shapes_text(shapes, source):
    out = [
        "# Kenney Crosshair Pack (CC0, kenney.nl): its shapes as polygons in 64-unit coordinates, y down, filled even-odd.",
        f"# Made by tools/kenney_shapes.py from {source}; each quadratic curve is {SEGMENTS} straight segments.",
        "# shape <name> <family>, then one line per polygon: p x y x y ...",
    ]
    for name, fam, polys in shapes:
        out.append(f"shape {name} {fam}")
        for p in polys:
            out.append("p " + " ".join(f"{num(x)} {num(y)}" for x, y in p))
    return "\n".join(out) + "\n"


def parse_text(text):
    shapes = []
    for line in text.splitlines():
        w = line.split()
        if not w or w[0].startswith("#"):
            continue
        if w[0] == "shape":
            shapes.append((w[1], w[2], []))
        elif w[0] == "p":
            v = [float(x) for x in w[1:]]
            shapes[-1][2].append([(v[i], v[i + 1]) for i in range(0, len(v) - 1, 2)])
    return shapes


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--pack", required=True, help="the pack's folder (holds Vector/Light)")
    ap.add_argument("--out", default=OUT, help=f"the file to write (default {OUT})")
    a = ap.parse_args()
    svgs = sorted((Path(a.pack).expanduser() / "Vector" / "Light").glob("*.svg"))
    if not svgs:
        raise SystemExit(f"no Vector/Light/*.svg under {a.pack}")
    shapes = []
    for p in svgs:
        polys, curved = read_svg(p)
        shapes.append((p.stem, family(polys, curved), polys))
    out = Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(shapes_text(shapes, "the pack's Vector/Light/*.svg"))
    counts = {}
    for _, f, _ in shapes:
        counts[f] = counts.get(f, 0) + 1
    print(f"{len(shapes)} shapes: " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())) + f" -> {out}")


if __name__ == "__main__":
    main()
