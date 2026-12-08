"""
Draws Disrupt's wordmark from Allo, Josh Puckett's typeface (https://allo.joshpuckett.me,
SIL Open Font License 1.1, in OFL.txt beside this file), as one SVG path, and writes
`src/components/ui/wordmark.generated.ts`. The app ships the outlines, not the font:
the name is the only text set in Allo, and it never changes.

    cd apps/desktop && uv run --with fonttools --with uharfbuzz python -I scripts/wordmark/make.py

The look is the owner's, from a sticker-style reference: Allo's variable font at its
heaviest (wght 900), drawn for headlines (opsz 32) and fully rounded (ROND 100),
leaned forward. Allo's obliques are separate static fonts at roundness 50, so the lean
is a shear of the round instance rather than one of them. HarfBuzz shapes the word,
so its kerning is Allo's own.
"""

import hashlib
import io
import json
import math
import urllib.request
import zipfile
from pathlib import Path

import uharfbuzz as hb
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

WORD = "Disrupt"
ZIP_URL = "https://allo.joshpuckett.me/downloads/Allo-1.2.4.zip"
ZIP_SHA256 = "8ad61ce18b8b95eafc9f4ed1d062d53f8705600d7cece0fe5fee52907eeb9ad3"
VARIABLE = "Allo-1.2.4/fonts/variable/AlloVariable.ttf"
AXES = {"wght": 900, "opsz": 32, "ROND": 100}
# Degrees the letters lean forward, a little more than Allo's own 9° obliques.
LEAN = 10
# The outline around the letters, in font units (2,048 to the em; caps are 1,490
# tall). About a fifth of a cap, as thick as the reference's.
OUTLINE = 230

OUT = Path(__file__).resolve().parents[2] / "src/components/ui/wordmark.generated.ts"


def variable_font() -> bytes:
    with urllib.request.urlopen(ZIP_URL) as response:
        archive = response.read()
    digest = hashlib.sha256(archive).hexdigest()
    if digest != ZIP_SHA256:
        raise SystemExit(f"Allo's zip changed: sha256 {digest}")
    with zipfile.ZipFile(io.BytesIO(archive)) as zipped:
        return zipped.read(VARIABLE)


def main() -> None:
    data = variable_font()
    hb_font = hb.Font(hb.Face(data))
    hb_font.set_variations(AXES)
    buffer = hb.Buffer()
    buffer.add_str(WORD)
    buffer.guess_segment_properties()
    hb.shape(hb_font, buffer, {})

    instance = instantiateVariableFont(TTFont(io.BytesIO(data)), AXES)
    glyphs = instance.getGlyphSet()
    order = instance.getGlyphOrder()
    shear = math.tan(math.radians(LEAN))

    path = SVGPathPen(glyphs, ntos=lambda n: f"{round(n, 1):g}")
    bounds = BoundsPen(glyphs)
    x = 0
    for info, position in zip(buffer.glyph_infos, buffer.glyph_positions):
        glyph = glyphs[order[info.codepoint]]
        # Font units grow upward and SVG's downward: flip y, and lean x by height.
        matrix = (1, 0, shear, -1, x + position.x_offset, -position.y_offset)
        glyph.draw(TransformPen(path, matrix))
        glyph.draw(TransformPen(bounds, matrix))
        x += position.x_advance

    left, top, right, bottom = bounds.bounds
    view = [
        math.floor(left - OUTLINE),
        math.floor(top - OUTLINE),
        math.ceil(right - left + 2 * OUTLINE),
        math.ceil(bottom - top + 2 * OUTLINE),
    ]
    OUT.write_text(
        "// Made by scripts/wordmark/make.py from Allo by Josh Puckett\n"
        "// (https://allo.joshpuckett.me, SIL Open Font License 1.1). Do not edit.\n\n"
        "/** The word, outlined, in font units with y down. */\n"
        f"export const WORDMARK_PATH =\n  {json.dumps(path.getCommands())};\n\n"
        "/** Where the word and its outline lie: x, y, width, height. */\n"
        f"export const WORDMARK_VIEW_BOX = {json.dumps(' '.join(map(str, view)))};\n\n"
        "/** The outline's width beyond the letters, in the same units. */\n"
        f"export const WORDMARK_OUTLINE = {OUTLINE};\n"
    )


if __name__ == "__main__":
    main()
