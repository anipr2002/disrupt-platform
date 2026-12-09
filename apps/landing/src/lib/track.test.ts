import { describe, expect, it } from "vitest";
import { COPIES, cardAlong, itemOf, nearestCard, recentred } from "./track";

describe("nearestCard", () => {
  it("should pick the card whose centre is nearest the middle", () => {
    expect(nearestCard([100, 500, 900], 520)).toBe(1);
    expect(nearestCard([100, 500, 900], 880)).toBe(2);
  });

  it("should pick the first of two cards equally near", () => {
    expect(nearestCard([100, 300], 200)).toBe(0);
  });

  it("should say -1 when the row is empty", () => {
    expect(nearestCard([], 200)).toBe(-1);
  });
});

describe("cardAlong", () => {
  it("should move by the step asked", () => {
    expect(cardAlong(2, 1, 6)).toBe(3);
    expect(cardAlong(2, -1, 6)).toBe(1);
  });

  it("should stop at the row's ends", () => {
    expect(cardAlong(0, -1, 6)).toBe(0);
    expect(cardAlong(5, 1, 6)).toBe(5);
  });

  it("should say -1 when the row is empty", () => {
    expect(cardAlong(0, 1, 0)).toBe(-1);
  });
});

describe("itemOf", () => {
  it("should name the same card in every copy", () => {
    expect(itemOf(1, 5)).toBe(1);
    expect(itemOf(6, 5)).toBe(1);
    expect(itemOf(11, 5)).toBe(1);
  });

  it("should go round before the first slot", () => {
    expect(itemOf(-1, 5)).toBe(4);
  });

  it("should say -1 when the row is empty", () => {
    expect(itemOf(3, 0)).toBe(-1);
  });
});

describe("recentred", () => {
  it("should put a slot in the first copy into the middle one", () => {
    expect(recentred(4, 5)).toBe(9);
  });

  it("should put a slot in the last copy into the middle one", () => {
    expect(recentred(10, 5)).toBe(5);
  });

  it("should leave a slot in the middle copy where it is", () => {
    expect(recentred(7, 5)).toBe(7);
  });

  it("should keep every slot it gives inside the row", () => {
    for (let slot = 0; slot < COPIES * 5; slot++) {
      const middle = recentred(slot, 5);
      expect(middle).toBeGreaterThanOrEqual(0);
      expect(middle).toBeLessThan(COPIES * 5);
    }
  });

  it("should say -1 when the row is empty", () => {
    expect(recentred(3, 0)).toBe(-1);
  });
});
