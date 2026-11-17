import { describe, expect, it } from "vitest";
import { PROMPT_GLYPHS_FONT } from "./prompt-glyphs.generated";
import { PROMPT_GLYPHS } from "./shell-prompt";

/** Geist Mono's width for every character, in units of 1/1,000 of the size. */
const GEIST_MONO_ADVANCE = 600;

const font = new DataView(
  Uint8Array.from(atob(PROMPT_GLYPHS_FONT), (char) => char.charCodeAt(0))
    .buffer,
);

/** Where a table starts in the font. */
function table(tag: string): number {
  const count = font.getUint16(4);
  for (let i = 0; i < count; i++) {
    const record = 12 + i * 16;
    const name = String.fromCharCode(
      ...[0, 1, 2, 3].map((n) => font.getUint8(record + n)),
    );
    if (name === tag) return font.getUint32(record + 8);
  }
  throw new Error(`no ${tag} table`);
}

/** The glyph the font's Windows Unicode character map gives `code`, or 0 for none. */
function glyphOf(code: number): number {
  const cmap = table("cmap");
  let sub = -1;
  for (let i = 0; i < font.getUint16(cmap + 2); i++) {
    const record = cmap + 4 + i * 8;
    if (font.getUint16(record) === 3 && font.getUint16(record + 2) === 1) {
      sub = cmap + font.getUint32(record + 4);
    }
  }
  if (sub < 0 || font.getUint16(sub) !== 4) throw new Error("no format 4 map");
  const segments = font.getUint16(sub + 6) / 2;
  const ends = sub + 14;
  const starts = ends + segments * 2 + 2;
  const deltas = starts + segments * 2;
  const offsets = deltas + segments * 2;
  for (let i = 0; i < segments; i++) {
    const start = font.getUint16(starts + i * 2);
    if (code > font.getUint16(ends + i * 2) || code < start) continue;
    const offset = font.getUint16(offsets + i * 2);
    const glyph =
      offset === 0
        ? code
        : font.getUint16(offsets + i * 2 + offset + (code - start) * 2);
    return (glyph + font.getInt16(deltas + i * 2)) & 0xffff;
  }
  return 0;
}

function advanceOf(glyph: number): number {
  const metrics = font.getUint16(table("hhea") + 34);
  return font.getUint16(table("hmtx") + Math.min(glyph, metrics - 1) * 4);
}

describe("the prompt's font", () => {
  it.each([
    ...PROMPT_GLYPHS,
  ])("draws %s as wide as a Geist Mono character", (char) => {
    const glyph = glyphOf(char.codePointAt(0) ?? 0);

    expect(glyph).not.toBe(0);
    expect(advanceOf(glyph)).toBe(GEIST_MONO_ADVANCE);
  });

  it("draws nothing it was not made for", () => {
    expect(glyphOf("W".codePointAt(0) ?? 0)).toBe(0);
  });
});
