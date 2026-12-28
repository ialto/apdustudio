# Makes the site's fonts (public/fonts/) from the Ubuntu fonts the repository holds: the characters its pages use, as
# WOFF2, about 145 KB for the four. Needs fontTools and brotli (`pip install fonttools brotli`). Run it again when the
# fonts change, or when a page needs a character they lack:
#
#   python site/scripts/fonts.py
#
# The Ubuntu Font Licence 1.0 (public/fonts/UFL.txt) lets a modified version be distributed under the original's name
# followed by "derivative" and a name of its own: a font cut down and converted is one, and its names say so.

import shutil
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "site/public/fonts"
ANDROID = REPO / "android/app/src/main/res/font"
FONTS = {
    "ubuntu-regular": REPO / "assets/fonts/Ubuntu-Regular.ttf",
    "ubuntu-medium": ANDROID / "ubuntu_medium.ttf",
    "ubuntu-mono-regular": ANDROID / "ubuntu_mono_regular.ttf",
    "ubuntu-mono-bold": ANDROID / "ubuntu_mono_bold.ttf",
}
# Basic Latin, Latin-1, Latin Extended-A (names), the dashes, quotes and signs of a text, and its comparisons. The
# fonts have no arrows: the system's font draws them.
CHARACTERS = [
    *range(0x20, 0x7F),
    *range(0xA0, 0x180),
    *(ord(c) for c in "–—‘’“”•…‹›€™−≠≤≥"),
]

OUT.mkdir(parents=True, exist_ok=True)
for name, source in FONTS.items():
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    font = TTFont(source, recalcTimestamp=False)
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=CHARACTERS)
    subsetter.subset(font)
    for record in font["name"].names:
        if record.nameID in (1, 4, 16):  # the family, the full name, the typographic family
            record.string = record.toUnicode() + " derivative ApduStudio Web"
        elif record.nameID == 6:  # the PostScript name, which takes no space
            record.string = record.toUnicode() + "-derivativeApduStudioWeb"
    font.flavor = "woff2"
    file = OUT / f"{name}.woff2"
    font.save(file)
    print(f"  {file.name}  {font['name'].getDebugName(4)}, {round(file.stat().st_size / 1024)} KB")
shutil.copyfile(REPO / "assets/fonts/UFL.txt", OUT / "UFL.txt")
