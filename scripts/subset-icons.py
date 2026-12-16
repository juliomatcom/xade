#!/usr/bin/env python3
"""Rebuilds assets/fonts/XadeIcons.ttf: the Phosphor glyphs that apps/desktop/src/ui/icons.rs names,
moved to U+10xxxx. Text fonts (Inter, JetBrains Mono, Nerd Fonts) fill the lower private use areas,
and Phosphor also draws a-z, so its own file cannot sit in a font fallback chain.

Usage: python3 scripts/subset-icons.py <Phosphor.ttf>
Needs fonttools==4.68.0. Phosphor.ttf is src/regular/Phosphor.ttf of @phosphor-icons/web@2.1.2 (MIT,
license in assets/fonts/Phosphor-MIT.txt).
"""

import math
import pathlib
import re
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable

OFFSET = 0x100000
# Phosphor's cursor (E1DC) leans 45° left; rotating 18° clockwise makes its left edge vertical
# like a desktop pointer while keeping the glyph centered and sized with the other icons.
CURSOR_CP = OFFSET + 0xE1DC
# Phosphor's upright bar chart rises like a signal meter; its horizontal one (E152) has uneven bars,
# so that one is stood up.
CHART_CP = OFFSET + 0xE152


def straighten_cursor(font: TTFont) -> None:
    gname = font.getBestCmap().get(CURSOR_CP)
    if not gname:
        return
    glyf = font["glyf"]
    g = glyf[gname]
    coords, _, _ = g.getCoordinates(glyf)
    rad = math.radians(-18.0)
    cos_a, sin_a = math.cos(rad), math.sin(rad)
    rot = [(x * cos_a - y * sin_a, x * sin_a + y * cos_a) for x, y in coords]
    xs = [p[0] for p in rot]
    ys = [p[1] for p in rot]
    scale = 800.0 / (max(ys) - min(ys))
    cx, cy = (min(xs) + max(xs)) / 2.0, (min(ys) + max(ys)) / 2.0
    for i, (x, y) in enumerate(rot):
        g.coordinates[i] = (round((x - cx) * scale + 512.0), round((y - cy) * scale + 448.0))
    g.recalcBounds(glyf)


def stand_chart_up(font: TTFont) -> None:
    gname = font.getBestCmap().get(CHART_CP)
    if not gname:
        return
    glyf = font["glyf"]
    g = glyf[gname]
    for i, (x, y) in enumerate(g.getCoordinates(glyf)[0]):
        g.coordinates[i] = (512 - (y - 448), 448 + (x - 512))
    g.recalcBounds(glyf)


if len(sys.argv) != 2:
    sys.exit(__doc__)
root = pathlib.Path(__file__).resolve().parent.parent
icons = (root / "apps/desktop/src/ui/icons.rs").read_text(encoding="utf-8")
wanted = sorted({int(h, 16) for h in re.findall(r"\\u\{(10[0-9A-Fa-f]{4})\}", icons)})

font = TTFont(sys.argv[1], recalcTimestamp=False)
available = font.getBestCmap()
missing = [f"{c - OFFSET:04x}" for c in wanted if c - OFFSET not in available]
if missing:
    sys.exit(f"not in Phosphor: {', '.join(missing)}")

options = subset.Options()
options.notdef_outline = True
options.recalc_timestamp = False
# The ligatures spell icon names out of a-z, which are dropped.
options.drop_tables += ["GSUB"]
subsetter = subset.Subsetter(options)
subsetter.populate(unicodes=[c - OFFSET for c in wanted])
subsetter.subset(font)

glyphs = font.getBestCmap()
table = CmapSubtable.newSubtable(12)
table.platformID, table.platEncID, table.language = 3, 10, 0
table.cmap = {c: glyphs[c - OFFSET] for c in wanted}
font["cmap"].tables = [table]
straighten_cursor(font)
stand_chart_up(font)
out = root / "assets/fonts/XadeIcons.ttf"
font.save(out)
print(f"{out.relative_to(root)}: {len(wanted)} icons, {out.stat().st_size} bytes")
