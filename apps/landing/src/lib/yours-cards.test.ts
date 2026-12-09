import { describe, expect, it } from "vitest";
import { REMOTE } from "./ticks";
import {
  clock,
  OPENING,
  readAfter,
  shownFor,
  waterfallAt,
} from "./yours-cards";

describe("OPENING", () => {
  it("should read what the platform measured, in as many requests", () => {
    expect(OPENING).toHaveLength(REMOTE.after.requests);
    expect(readAfter(OPENING.length)).toBe(REMOTE.after.megabytes);
    expect(Math.max(...OPENING.map((r) => r.end))).toBe(REMOTE.after.seconds);
  });

  it("should ask for no index before the summary that says where they are", () => {
    const [summary, ...indexes] = OPENING;
    expect(summary?.what).toBe("Summary");
    for (const request of indexes) {
      expect(request.start).toBeGreaterThanOrEqual(summary?.end ?? Infinity);
    }
  });

  it("should cover the file from its start to its summary, in order", () => {
    const indexes = OPENING.slice(1);
    expect(indexes[0]?.from).toBe(0);
    expect(indexes.at(-1)?.to).toBe(OPENING[0]?.from);
    indexes.slice(1).forEach((request, i) => {
      expect(request.from).toBe(indexes[i]?.to);
    });
  });
});

describe("readAfter", () => {
  it("should be nothing before any request comes back", () => {
    expect(readAfter(0)).toBe(0);
  });

  it("should add each request as it comes back", () => {
    expect(readAfter(1)).toBe(0.31);
    expect(readAfter(2)).toBe(0.49);
  });

  it("should stop at the whole", () => {
    expect(readAfter(20)).toBe(REMOTE.after.megabytes);
  });
});

describe("waterfallAt", () => {
  it("should place the span across the width", () => {
    expect(waterfallAt(0, 0.8, 400)).toBe(0);
    expect(waterfallAt(0.4, 0.8, 400)).toBe(200);
    expect(waterfallAt(0.8, 0.8, 400)).toBe(400);
  });

  it("should hold times outside the span to its ends", () => {
    expect(waterfallAt(-1, 0.8, 400)).toBe(0);
    expect(waterfallAt(3, 0.8, 400)).toBe(400);
  });
});

describe("clock", () => {
  it("should write minutes and two places of seconds", () => {
    expect(clock(120)).toBe("2:00");
    expect(clock(112)).toBe("1:52");
    expect(clock(9)).toBe("0:09");
  });

  it("should round a part second up, so 0:00 means none left", () => {
    expect(clock(0.2)).toBe("0:01");
  });

  it("should stop at 0:00", () => {
    expect(clock(-3)).toBe("0:00");
  });
});

describe("shownFor", () => {
  it("should show every device when none is chosen", () => {
    expect(shownFor("rover-01", null)).toBe(true);
  });

  it("should show only the chosen device", () => {
    expect(shownFor("rover-02", "rover-02")).toBe(true);
    expect(shownFor("arm-cell-1", "rover-02")).toBe(false);
  });
});
