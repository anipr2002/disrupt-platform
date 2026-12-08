import { describe, expect, it } from "vitest";
import {
  baseline,
  fontOf,
  linesOf,
  paints,
  radius,
  rings,
  shownText,
  transformed,
} from "./paint-rules";

describe("paints", () => {
  it("should paint opaque and partly clear colours but not clear ones", () => {
    expect(paints("rgb(24, 24, 27)")).toBe(true);
    expect(paints("rgba(0, 0, 0, 0.05)")).toBe(true);
    expect(paints("rgba(0, 0, 0, 0)")).toBe(false);
    expect(paints("rgb(0 0 0 / 0%)")).toBe(false);
    expect(paints("transparent")).toBe(false);
  });
});

describe("radius", () => {
  it("should read pixels and percentages, kept within half the box", () => {
    expect(radius("8px", 100, 40)).toBe(8);
    expect(radius("9999px", 100, 40)).toBe(20);
    expect(radius("50%", 30, 30)).toBe(15);
    expect(radius("6px 2px", 100, 40)).toBe(6);
  });
});

describe("rings", () => {
  it("should find the hairline rings the app draws with box shadows", () => {
    expect(
      rings(
        "rgba(0, 0, 0, 0.1) 0px 0px 0px 1px inset, rgb(99, 102, 241) 0px 0px 0px 2px",
      ),
    ).toEqual([
      { inset: true, spread: 1, color: "rgba(0, 0, 0, 0.1)" },
      { inset: false, spread: 2, color: "rgb(99, 102, 241)" },
    ]);
  });

  it("should leave out shadows with an offset or a blur, and none", () => {
    expect(rings("rgba(0, 0, 0, 0.1) 0px 4px 12px 0px")).toEqual([]);
    expect(rings("none")).toEqual([]);
  });
});

describe("linesOf", () => {
  const box = (left: number, top: number) => ({
    left,
    top,
    width: 6,
    height: 16,
  });

  it("should break text where a character sits lower than the one before", () => {
    expect(
      linesOf([box(0, 0), box(6, 0), null, box(0, 16), box(6, 16)]),
    ).toEqual([
      { start: 0, end: 3, left: 0, top: 0, height: 16 },
      { start: 3, end: 5, left: 0, top: 16, height: 16 },
    ]);
  });

  it("should keep characters at slightly different heights on one line", () => {
    expect(linesOf([box(0, 0), box(6, 1)])).toHaveLength(1);
  });
});

describe("shownText", () => {
  it("should collapse and trim spaces unless the style keeps them", () => {
    expect(shownText("  a\n   b ", false)).toBe("a b");
    expect(shownText("  a  b\n", true)).toBe("  a  b");
  });
});

describe("transformed", () => {
  it("should transform text as the style says", () => {
    expect(transformed("stop now", "uppercase")).toBe("STOP NOW");
    expect(transformed("stop now", "capitalize")).toBe("Stop Now");
    expect(transformed("Stop", "none")).toBe("Stop");
  });
});

describe("fontOf and baseline", () => {
  it("should write the canvas font and centre the glyphs in their line", () => {
    expect(
      fontOf({
        fontStyle: "normal",
        fontWeight: "500",
        fontSize: "13px",
        fontFamily: "Inter, sans-serif",
      }),
    ).toBe("normal 500 13px Inter, sans-serif");
    expect(baseline(100, 20, 12, 4)).toBe(114);
  });
});
