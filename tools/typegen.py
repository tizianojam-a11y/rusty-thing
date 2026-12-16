"""Prepara i caratteri dei documenti: quattro facce di Inter, con i soli segni che si leggono sul tablet.

    python tools/typegen.py

Parte dai due caratteri variabili del crate `damascene-fonts-inter` 0.1.0 (Inter 4.001, licenza OFL 1.1) e scrive
`crates/rusty-type/assets/*.ttf`. Serve `pip install fonttools`. La compilazione non ne ha bisogno.
"""

import glob
import os

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates", "rusty-type", "assets")
FROM = glob.glob(os.path.expanduser("~/.cargo/registry/src/*/damascene-fonts-inter-0.1.0/fonts"))[0]

# Ogni lingua che si scrive con lettere latine, greche o cirilliche, la punteggiatura, le monete, frecce e matematica.
CHARS = [
    (0x20, 0x7E), (0xA0, 0x2AF), (0x2B0, 0x52F), (0x1E00, 0x1FFF), (0x2010, 0x2027), (0x2030, 0x205E),
    (0x2070, 0x209F), (0x20A0, 0x20CF), (0x2100, 0x21FF), (0x2200, 0x22FF), (0x2300, 0x23FF), (0x2460, 0x2473),
    (0x2500, 0x27BF), 
]


def main():
    chars = {c for a, b in CHARS for c in range(a, b + 1)}
    files = {f.lower(): os.path.join(FROM, f) for f in os.listdir(FROM) if f.lower().endswith(".ttf")}
    italic = next(p for f, p in files.items() if "italic" in f)
    upright = next(p for f, p in files.items() if "italic" not in f)
    for name, path, weight in [("regular", upright, 400), ("bold", upright, 680), ("italic", italic, 400), ("bold-italic", italic, 680)]:
        font = TTFont(path)
        axes = {a.axisTag: a.defaultValue for a in font["fvar"].axes}
        axes["wght"] = weight
        if "opsz" in axes:
            # Il disegno per i corpi piccoli: sul pannello il testo è quasi sempre tra 18 e 30 pixel.
            axes["opsz"] = next(a for a in font["fvar"].axes if a.axisTag == "opsz").minValue
        instancer.instantiateVariableFont(font, axes, inplace=True)
        options = subset.Options(layout_features=[], hinting=False, name_IDs=[0, 13], glyph_names=False, notdef_outline=True)
        options.drop_tables += ["GSUB", "GPOS", "GDEF", "STAT", "MVAR", "HVAR", "DSIG", "gasp", "meta"]
        s = subset.Subsetter(options)
        s.populate(unicodes=chars)
        s.subset(font)
        to = os.path.join(OUT, name + ".ttf")
        font.save(to)
        print(name, os.path.getsize(to), "byte,", len(font.getGlyphOrder()), "segni,", len(font.getBestCmap()), "caratteri")


main()
