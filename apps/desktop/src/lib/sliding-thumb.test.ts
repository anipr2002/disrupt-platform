import { describe, expect, it } from "vitest";
import {
  boxWithin,
  LINE_PX,
  PLACE,
  type Placed,
  SLIDE,
  thumbBox,
  thumbTransition,
} from "./sliding-thumb";

function placed(
  offsetLeft: number,
  offsetTop: number,
  offsetParent: Placed | null,
  size = { offsetWidth: 0, offsetHeight: 0 },
): Placed {
  return { offsetLeft, offsetTop, offsetParent, ...size };
}

describe("boxWithin", () => {
  it("should read an option's place from its offsets when the row is its offset parent", () => {
    const row = placed(500, 300, null);
    const option = placed(42, 2, row, { offsetWidth: 60, offsetHeight: 24 });
    expect(boxWithin(option, row)).toEqual({
      x: 42,
      y: 2,
      width: 60,
      height: 24,
    });
  });

  it("should add up the offsets of positioned wrappers between the option and the row", () => {
    const row = placed(0, 0, null);
    const wrapper = placed(120, 0, row);
    const tab = placed(12, 4, wrapper, { offsetWidth: 80, offsetHeight: 20 });
    expect(boxWithin(tab, row)).toEqual({
      x: 132,
      y: 4,
      width: 80,
      height: 20,
    });
  });

  it("should give nothing when the row is not among the option's offset parents", () => {
    const row = placed(0, 0, null);
    const elsewhere = placed(0, 0, null);
    expect(boxWithin(placed(10, 0, elsewhere), row)).toBeNull();
  });
});

describe("thumbBox", () => {
  const option = { x: 100, y: 0, width: 80, height: 32 };

  it("should cover the whole option for a pill", () => {
    expect(thumbBox(option, "raised")).toEqual(option);
    expect(thumbBox(option, "soft", 12)).toEqual(option);
  });

  it("should run along the option's bottom, inset from its sides, for a line", () => {
    expect(thumbBox(option, "line", 12)).toEqual({
      x: 112,
      y: 32 - LINE_PX,
      width: 56,
      height: LINE_PX,
    });
  });

  it("should never give a line a negative width under a narrow option", () => {
    expect(thumbBox({ ...option, width: 10 }, "line", 12).width).toBe(0);
  });
});

describe("thumbTransition", () => {
  const clicked = {
    chosenChanged: true,
    shownBefore: true,
    input: "pointer" as const,
    reducedMotion: false,
  };

  it("should slide to an option chosen with the pointer", () => {
    expect(thumbTransition(clicked)).toBe(SLIDE);
  });

  it("should place the thumb at once when the option was chosen from the keyboard", () => {
    expect(thumbTransition({ ...clicked, input: "keyboard" })).toBe(PLACE);
  });

  it("should place the thumb at once for someone who asks for less motion", () => {
    expect(thumbTransition({ ...clicked, reducedMotion: true })).toBe(PLACE);
  });

  it("should place the thumb at once on its first paint", () => {
    expect(thumbTransition({ ...clicked, shownBefore: false })).toBe(PLACE);
  });

  it("should place the thumb at once when only the row's size changed", () => {
    expect(thumbTransition({ ...clicked, chosenChanged: false })).toBe(PLACE);
  });

  it("should keep sliding to the new place when the row resizes during a slide", () => {
    expect(
      thumbTransition({ ...clicked, chosenChanged: false, sliding: true }),
    ).toBe(SLIDE);
  });

  it("should not slide on a resize during a slide for someone who asks for less motion", () => {
    expect(
      thumbTransition({
        ...clicked,
        chosenChanged: false,
        sliding: true,
        reducedMotion: true,
      }),
    ).toBe(PLACE);
  });

  it("should settle within the 200 ms every motion here holds to, without bouncing", () => {
    expect(SLIDE.visualDuration).toBeLessThanOrEqual(0.2);
    expect(SLIDE.bounce).toBe(0);
  });
});
