import { describe, expect, it } from "vitest";
import type { Placed, Rect } from "./layout";
import { LEAST_HEIGHT, LEAST_WIDTH, longerSide, spotFor } from "./placement";

const rect = (width: number, height: number): Rect => ({
  x: 0,
  y: 0,
  width,
  height,
});

const placed = (panels: Record<string, Rect>): Placed => ({
  stacks: [],
  dividers: [],
  panels: new Map(Object.entries(panels)),
  levels: new Map(),
  pages: [],
});

describe("longerSide", () => {
  it("should split a wide panel to the right and a tall one below", () => {
    expect(longerSide(rect(800, 400))).toBe("right");
    expect(longerSide(rect(400, 800))).toBe("bottom");
  });

  it("should split a square panel to the right", () => {
    expect(longerSide(rect(500, 500))).toBe("right");
  });
});

describe("spotFor", () => {
  it("should name no place when nothing is shown", () => {
    expect(spotFor(null, null)).toEqual({ near: null, zone: "right" });
    expect(spotFor(placed({}), "a")).toEqual({ near: null, zone: "right" });
  });

  it("should go beside the largest panel when none is named", () => {
    const shown = placed({
      small: rect(400, 300),
      large: rect(1000, 700),
      wide: rect(1200, 300),
    });

    expect(spotFor(shown, null).near).toBe("large");
  });

  it("should go beside the panel named when it is shown", () => {
    const shown = placed({ small: rect(700, 500), large: rect(1000, 700) });

    expect(spotFor(shown, "small").near).toBe("small");
  });

  it("should go beside the largest panel when the one named is not shown", () => {
    const shown = placed({ small: rect(700, 500), large: rect(1000, 700) });

    expect(spotFor(shown, "hidden").near).toBe("large");
  });

  it("should split along the longer side", () => {
    expect(spotFor(placed({ a: rect(1000, 600) }), null).zone).toBe("right");
    expect(spotFor(placed({ a: rect(600, 1000) }), null).zone).toBe("bottom");
  });

  it("should split to the right while each half is at least the least width", () => {
    const wide = rect(LEAST_WIDTH * 2, LEAST_HEIGHT * 2 - 2);

    expect(spotFor(placed({ a: wide }), null).zone).toBe("right");
  });

  it("should split along the shorter side when halving the longer leaves too little width", () => {
    const narrow = rect(LEAST_WIDTH * 2 - 2, LEAST_WIDTH * 2 - 4);

    expect(spotFor(placed({ a: narrow }), null).zone).toBe("bottom");
  });

  it("should stack as a tab when neither half would be large enough", () => {
    const small = rect(LEAST_WIDTH * 2 - 1, LEAST_HEIGHT * 2 - 1);

    expect(spotFor(placed({ a: small }), null)).toEqual({
      near: "a",
      zone: "center",
    });
  });

  it("should hold the least sizes at 320 px across and 200 px down", () => {
    expect([LEAST_WIDTH, LEAST_HEIGHT]).toEqual([320, 200]);
  });
});
