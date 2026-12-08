/**
 * The rules the frame painter (`paint.ts`) follows to draw the page's DOM into a canvas
 * from computed styles: colours worth painting, rounded corners, the box shadows the app
 * draws its hairlines with, text as the page wraps and collapses it, and fonts. No DOM
 * here, so each is tested in Node.
 */

/** Whether a computed colour paints anything: not `transparent`, not alpha 0. */
export function paints(color: string): boolean {
  if (color === "" || color === "transparent") return false;
  const alpha = /rgba?\([^)]*[,/]\s*([\d.]+%?)\s*\)$/.exec(color);
  if (!alpha) return true;
  const value = alpha[1].endsWith("%")
    ? Number.parseFloat(alpha[1]) / 100
    : Number.parseFloat(alpha[1]);
  return value > 0;
}

/** A computed length in pixels: `12px` → 12; anything else 0. */
export function px(length: string): number {
  const value = Number.parseFloat(length);
  return Number.isFinite(value) ? value : 0;
}

/**
 * A corner's radius from its computed value (`8px`, `8px 4px`, `50%`) for a box
 * `width` × `height`, kept within half the box as the browser keeps it.
 */
export function radius(value: string, width: number, height: number): number {
  const first = value.trim().split(/\s+/)[0] ?? "0";
  const r = first.endsWith("%")
    ? (Number.parseFloat(first) / 100) * Math.min(width, height)
    : px(first);
  return Math.max(0, Math.min(r, width / 2, height / 2));
}

/** A ring a box shadow draws: no offset, no blur, only spread, as hairlines are. */
export interface Ring {
  inset: boolean;
  spread: number;
  color: string;
}

/**
 * The rings in a computed `box-shadow`, such as `rgba(0, 0, 0, 0.1) 0px 0px 0px 1px
 * inset`, which the app's hairlines are; shadows with an offset or a blur are left out.
 */
export function rings(boxShadow: string): Ring[] {
  if (boxShadow === "none" || boxShadow === "") return [];
  const out: Ring[] = [];
  // Commas inside colours are not shadow separators.
  for (const shadow of boxShadow.split(/,(?![^(]*\))/)) {
    const color =
      /(rgba?\([^)]*\)|oklch\([^)]*\)|#[0-9a-f]+|[a-z]+(?=\s|$))/i.exec(
        shadow.replace(/\binset\b/, ""),
      );
    const lengths = [...shadow.matchAll(/(-?[\d.]+)px/g)].map((m) =>
      Number.parseFloat(m[1]),
    );
    const [x = 0, y = 0, blur = 0, spread = 0] = lengths;
    if (!color || x !== 0 || y !== 0 || blur !== 0 || spread <= 0) continue;
    if (!paints(color[1])) continue;
    out.push({ inset: /\binset\b/.test(shadow), spread, color: color[1] });
  }
  return out;
}

/** The canvas font for a computed style's parts. */
export function fontOf(style: {
  fontStyle: string;
  fontWeight: string;
  fontSize: string;
  fontFamily: string;
}): string {
  return `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
}

/** Whether `whiteSpace` keeps spaces and line breaks as written. */
export function keepsSpaces(whiteSpace: string): boolean {
  return whiteSpace.startsWith("pre") || whiteSpace === "break-spaces";
}

/** Text as `text-transform` shows it. */
export function transformed(text: string, transform: string): string {
  if (transform === "uppercase") return text.toUpperCase();
  if (transform === "lowercase") return text.toLowerCase();
  if (transform === "capitalize")
    return text.replace(/\b\p{L}/gu, (c) => c.toUpperCase());
  return text;
}

/** One character's box on the page, as a range around it gives it. */
export interface CharBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** A line of text to draw: from `start` to `end` in the text, at the first's box. */
export interface TextLine {
  start: number;
  end: number;
  left: number;
  top: number;
  height: number;
}

/**
 * The lines the page broke text into, from each character's box: a new line wherever a
 * character sits lower than the one before. Characters with no box (spaces collapsed
 * away) join the line they are in.
 */
export function linesOf(boxes: readonly (CharBox | null)[]): TextLine[] {
  const lines: TextLine[] = [];
  let line: TextLine | null = null;
  boxes.forEach((box, i) => {
    if (!box || (box.width === 0 && box.height === 0)) {
      if (line) line.end = i + 1;
      return;
    }
    if (line && box.top < line.top + line.height / 2) {
      line.end = i + 1;
      return;
    }
    line = {
      start: i,
      end: i + 1,
      left: box.left,
      top: box.top,
      height: box.height,
    };
    lines.push(line);
  });
  return lines;
}

/**
 * The text of a line as drawn: runs of spaces collapsed to one and trimmed, unless the
 * style keeps them.
 */
export function shownText(text: string, keep: boolean): string {
  return keep ? text.replace(/\n$/, "") : text.replace(/\s+/g, " ").trim();
}

/**
 * Where the baseline of text in a line box `top`, `height` tall sits, for a font
 * `ascent` above and `descent` below its baseline: centred as the browser centres the
 * glyphs' box in the line.
 */
export function baseline(
  top: number,
  height: number,
  ascent: number,
  descent: number,
): number {
  return top + (height - (ascent + descent)) / 2 + ascent;
}
