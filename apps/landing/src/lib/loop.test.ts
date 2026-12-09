import { describe, expect, it } from "vitest";
import { shownStep, stepAt } from "./loop";

describe("stepAt", () => {
  it("should show the first step at the start", () => {
    expect(stepAt(0, [100, 200])).toBe(0);
  });

  it("should move to the next step once a step's time is up", () => {
    expect(stepAt(99, [100, 200])).toBe(0);
    expect(stepAt(100, [100, 200])).toBe(1);
  });

  it("should go round again after the last step", () => {
    expect(stepAt(300, [100, 200])).toBe(0);
    expect(stepAt(1150, [100, 200])).toBe(1);
  });

  it("should skip steps held for no time", () => {
    expect(stepAt(50, [0, 100])).toBe(1);
  });

  it("should stay on the first step when there is nothing to play", () => {
    expect(stepAt(500, [])).toBe(0);
    expect(stepAt(500, [0, 0])).toBe(0);
  });
});

describe("shownStep", () => {
  it("should show the step reached while the card plays", () => {
    expect(
      shownStep({ step: 1, still: 3, playing: true, reduced: false }),
    ).toBe(1);
  });

  it("should show the still step when the card is at the side", () => {
    expect(
      shownStep({ step: 1, still: 3, playing: false, reduced: false }),
    ).toBe(3);
  });

  it("should show the still step to someone who asked for less motion", () => {
    expect(shownStep({ step: 1, still: 3, playing: true, reduced: true })).toBe(
      3,
    );
  });
});
