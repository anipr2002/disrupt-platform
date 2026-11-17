"""
Makes the font that draws the shell prompt's shapes, which Geist Mono lacks: the
half-circles that cap the prompt's bar, the arrow between its parts, and the chevron
typed after. Writes `src/lib/workbench/prompt-glyphs.generated.ts`.

    cd apps/desktop && uv run --with fonttools python scripts/prompt-glyphs.py

The shapes are the app's own, at the code points Powerline fonts use, so the
terminal leaves their colours as they are instead of raising their contrast. Each is
as wide as a Geist Mono character, and the bar's shapes are as tall as a terminal
row, which the terminal clips to:

- The terminal is set at 12 px with a line height of 1.25. WebKit rounds Geist Mono's
  ascent (1005) and descent (295) to 12 px and 4 px, so a row is 20 px, and its
  baseline sits 14 px down: 1,167 units above the baseline and 500 below. Chrome,
  which does not round, puts them at 1,188 and 478. The shapes reach a little past
  both, so no light line shows above or below them.
- They also reach 30 units into the cell beside them on their flat side, under or over
  a background of the same colour, so no seam shows between them.
"""

import base64
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.t2CharStringPen import T2CharStringPen

UNITS = 1000
ADVANCE = 600
TOP = 1200
BOTTOM = -510
MIDDLE = (TOP + BOTTOM) / 2
OVERLAP = 30
# A circle drawn with cubic curves puts its control points this far along.
KAPPA = 0.5523


def arrow(pen):
    """U+E0B0: a solid triangle pointing right, the arrow from one part to the next."""
    pen.moveTo((-OVERLAP, TOP))
    pen.lineTo((ADVANCE, MIDDLE))
    pen.lineTo((-OVERLAP, BOTTOM))
    pen.closePath()


def right_cap(pen):
    """U+E0B4: a half-circle, flat on the left, which ends the bar."""
    width = ADVANCE + OVERLAP
    half = (TOP - BOTTOM) / 2
    pen.moveTo((-OVERLAP, TOP))
    pen.curveTo(
        (-OVERLAP + width * KAPPA, TOP),
        (ADVANCE, MIDDLE + half * KAPPA),
        (ADVANCE, MIDDLE),
    )
    pen.curveTo(
        (ADVANCE, MIDDLE - half * KAPPA),
        (-OVERLAP + width * KAPPA, BOTTOM),
        (-OVERLAP, BOTTOM),
    )
    pen.closePath()


def left_cap(pen):
    """U+E0B6: a half-circle, flat on the right, which starts the bar."""
    width = ADVANCE + OVERLAP
    half = (TOP - BOTTOM) / 2
    right = ADVANCE + OVERLAP
    pen.moveTo((right, TOP))
    pen.lineTo((right, BOTTOM))
    pen.curveTo(
        (right - width * KAPPA, BOTTOM),
        (0, MIDDLE - half * KAPPA),
        (0, MIDDLE),
    )
    pen.curveTo(
        (0, MIDDLE + half * KAPPA),
        (right - width * KAPPA, TOP),
        (right, TOP),
    )
    pen.closePath()


def chevron(pen):
    """U+276F: a heavy chevron, where the typing goes, on the text's own line."""
    pen.moveTo((110, 640))
    pen.lineTo((270, 640))
    pen.lineTo((510, 330))
    pen.lineTo((270, 20))
    pen.lineTo((110, 20))
    pen.lineTo((350, 330))
    pen.closePath()


SHAPES = {
    0xE0B0: ("arrow", arrow),
    0xE0B4: ("rightCap", right_cap),
    0xE0B6: ("leftCap", left_cap),
    0x276F: ("chevron", chevron),
}


def build() -> bytes:
    names = [".notdef"] + [name for name, _ in SHAPES.values()]
    builder = FontBuilder(UNITS, isTTF=False)
    builder.setupGlyphOrder(names)
    builder.setupCharacterMap({code: name for code, (name, _) in SHAPES.items()})
    strings = {}
    lefts = {}
    for name, draw in [(".notdef", lambda pen: None), *SHAPES.values()]:
        pen = T2CharStringPen(ADVANCE, None)
        draw(pen)
        strings[name] = pen.getCharString()
        bounds = BoundsPen(None)
        draw(bounds)
        lefts[name] = round(bounds.bounds[0]) if bounds.bounds else 0
    names_table = {"familyName": "Disrupt Prompt", "styleName": "Regular"}
    builder.setupCFF("DisruptPrompt-Regular", {"FullName": "Disrupt Prompt"}, strings, {})
    builder.setupHorizontalMetrics(
        {name: (ADVANCE, lefts[name]) for name in names}
    )
    builder.setupHorizontalHeader(ascent=1005, descent=-295)
    builder.setupNameTable(names_table)
    builder.setupOS2(
        sTypoAscender=1005,
        sTypoDescender=-295,
        usWinAscent=1088,
        usWinDescent=394,
    )
    builder.setupPost()
    path = Path(__file__).with_name("prompt-glyphs.otf")
    builder.save(path)
    data = path.read_bytes()
    path.unlink()
    return data


def main():
    data = build()
    encoded = base64.b64encode(data).decode("ascii")
    out = Path(__file__).parent.parent / "src/lib/workbench/prompt-glyphs.generated.ts"
    out.write_text(
        "// Made by scripts/prompt-glyphs.py. Do not edit; run it again.\n\n"
        "/** The font that draws the prompt's shapes, as an OpenType file in base64. */\n"
        f'export const PROMPT_GLYPHS_FONT =\n  "{encoded}";\n'
    )
    print(f"{out}: {len(data)} bytes of font")


if __name__ == "__main__":
    main()
