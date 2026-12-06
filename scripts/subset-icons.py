#!/usr/bin/env python3
"""Rebuilds assets/fonts/XadeIcons.ttf: the Phosphor glyphs that apps/desktop/src/ui/icons.rs names,
moved to U+10xxxx. Text fonts (Inter, JetBrains Mono, Nerd Fonts) fill the lower private use areas,
and Phosphor also draws a-z, so its own file cannot sit in a font fallback chain.

Usage: python3 scripts/subset-icons.py <Phosphor.ttf>
Needs fonttools==4.68.0. Phosphor.ttf is src/regular/Phosphor.ttf of @phosphor-icons/web@2.1.2 (MIT,
license in assets/fonts/Phosphor-MIT.txt).
"""

import pathlib
import re
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable

OFFSET = 0x100000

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
out = root / "assets/fonts/XadeIcons.ttf"
font.save(out)
print(f"{out.relative_to(root)}: {len(wanted)} icons, {out.stat().st_size} bytes")
