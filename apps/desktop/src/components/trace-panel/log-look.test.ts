import { describe, expect, it } from "vitest";
import { LEVEL_LOOK } from "./log-look";

describe("LEVEL_LOOK", () => {
  it("draws errors in red and warnings in amber, wherever they appear", () => {
    for (const look of Object.values(LEVEL_LOOK.error)) {
      if (look !== "") expect(look).toMatch(/red/);
    }
    for (const part of ["badge", "message", "row", "mark"] as const) {
      expect(LEVEL_LOOK.warn[part]).toMatch(/amber/);
    }
  });

  it("gives every level its own badge and mark", () => {
    const badges = new Set(Object.values(LEVEL_LOOK).map((l) => l.badge));
    const marks = new Set(Object.values(LEVEL_LOOK).map((l) => l.mark));

    expect(badges.size).toBe(4);
    expect(marks.size).toBe(4);
  });
});
