import { describe, expect, it } from "vitest";
import { density, EXACT_UNTIL, MEMORY, memoryAt } from "./ticks";

describe("density", () => {
  it("should leave every column of a gap empty", () => {
    const columns = density(3, 40, [[10, 14]]);
    expect(columns.slice(10, 14)).toEqual([0, 0, 0, 0]);
  });

  it("should fill every column outside a gap", () => {
    const columns = density(3, 40, [[10, 14]]);
    for (const [i, v] of columns.entries()) {
      if (i >= 10 && i < 14) continue;
      expect(v).toBeGreaterThan(0);
      expect(v).toBeLessThanOrEqual(1);
    }
  });

  it("should be the same on every call", () => {
    expect(density(5, 20)).toEqual(density(5, 20));
  });
});

describe("memoryAt", () => {
  it("should end at the measured peak before", () => {
    expect(memoryAt(MEMORY.messages, "before")).toBe(MEMORY.beforeMegabytes);
  });

  it("should end at the measured peak after", () => {
    expect(memoryAt(MEMORY.messages, "after")).toBe(MEMORY.afterMegabytes);
  });

  it("should hold flat after counts take over", () => {
    expect(memoryAt(EXACT_UNTIL, "after")).toBe(MEMORY.afterMegabytes);
    expect(memoryAt(EXACT_UNTIL * 3, "after")).toBe(MEMORY.afterMegabytes);
  });

  it("should never hold more after than before past the start", () => {
    for (let m = EXACT_UNTIL; m <= MEMORY.messages; m += 1_000_000) {
      expect(memoryAt(m, "after")).toBeLessThan(memoryAt(m, "before"));
    }
  });
});
