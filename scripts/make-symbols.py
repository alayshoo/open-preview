"""Subsets Material Symbols Rounded to the icons Open Preview draws.

Writes assets/fonts/MaterialSymbolsRounded-{outline,fill,light}.ttf: static
instances (24px optical size, no grade) of the variable font, outlined and
filled at weight 400 and outlined at 300 for the window controls, holding only
the glyphs below at their codepoints (egui has no ligatures). src/ui/icons.rs
names the same codepoints. Requires fontTools and brotli.

Usage: python3 scripts/make-symbols.py path/to/material-symbols-rounded.woff2
  (the variable "full" woff2 from @fontsource-variable/material-symbols-rounded)
"""

import pathlib
import sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset

NAMES = """play_arrow pause replay replay_10 forward_10 skip_previous skip_next volume_up volume_down volume_mute volume_off
subtitles subtitles_off graphic_eq open_in_full close_fullscreen check keyboard more_horiz keep remove crop_square
filter_none close folder_open star translate format_size timer note_add restart_alt link add error""".split()

SRC = sys.argv[1]
OUT = pathlib.Path(__file__).resolve().parent.parent / 'assets' / 'fonts'
src = TTFont(SRC)
cmap = src.getBestCmap()
rev = {}
for cp, g in cmap.items(): rev.setdefault(g, cp)
# name -> glyph via the ligature table
lig = {}
gsub = src['GSUB'].table
chars = {g: chr(cp) for cp, g in cmap.items()}
for lookup in gsub.LookupList.Lookup:
    for st in lookup.SubTable:
        if st.LookupType == 7: st = st.ExtSubTable
        if getattr(st, 'LookupType', None) != 4: continue
        for first, ligs in st.ligatures.items():
            for l in ligs:
                word = chars.get(first, '?') + ''.join(chars.get(c, '?') for c in l.Component)
                lig[word] = l.LigGlyph
out = {}
for n in NAMES:
    g = lig[n]
    out[n] = (g, rev.get(g))
missing = [n for n, (g, cp) in out.items() if cp is None]
if missing:
    sys.exit(f'no codepoint for {missing}')
for n, (g, cp) in out.items():
    print(f'{n:18} U+{cp:04X}')

for name, fill, wght in [('outline', 0, 400), ('fill', 1, 400), ('light', 0, 300)]:
    f = TTFont(SRC)
    f = instancer.instantiateVariableFont(f, {'FILL': fill, 'wght': wght, 'GRAD': 0, 'opsz': 24})
    f.flavor = None
    opts = subset.Options(); opts.layout_features = []; opts.name_IDs = ['*']; opts.notdef_outline = True
    s = subset.Subsetter(opts); s.populate(unicodes=[cp for _, cp in out.values()]); s.subset(f)
    f.save(OUT / f'MaterialSymbolsRounded-{name}.ttf')
