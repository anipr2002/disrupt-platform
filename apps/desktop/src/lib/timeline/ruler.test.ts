import { describe, expect, it } from "vitest";
import { elapsedLabel, rulerTicks, tickLabel } from "./ruler";

/** 14:02:00.000 */
const DAY = (14 * 60 + 2) * 60_000;

describe("tickLabel", () => {
  it("should write hours and minutes for steps of a minute or more", () => {
    expect(tickLabel(DAY, 60_000)).toBe("14:02");
  });

  it("should add seconds for steps under a minute", () => {
    expect(tickLabel(DAY + 30_000, 10_000)).toBe("14:02:30");
  });

  it("should add milliseconds for steps under a second", () => {
    expect(tickLabel(DAY + 31_200, 100)).toBe("14:02:31.200");
  });
});

describe("rulerTicks", () => {
  it("should label round seconds when the whole run is in view", () => {
    const { stepMs, major } = rulerTicks(0, 90_000, 1200, DAY);
    expect(stepMs).toBe(10_000);
    expect(major.map((tick) => tick.label)).toEqual([
      "14:02:00",
      "14:02:10",
      "14:02:20",
      "14:02:30",
      "14:02:40",
      "14:02:50",
      "14:03:00",
      "14:03:10",
      "14:03:20",
      "14:03:30",
    ]);
  });

  it("should change scale to milliseconds when zoomed in", () => {
    const { major } = rulerTicks(31_000, 1_000, 1200, DAY);
    expect(major[0].label).toBe("14:02:31.000");
    expect(major[1].label).toBe("14:02:31.100");
  });

  it("should keep labels at least the spacing apart", () => {
    for (const span of [37, 950, 12_345, 90_000, 3_600_000]) {
      const { major } = rulerTicks(0, span, 1000, DAY);
      for (let i = 1; i < major.length; i++) {
        expect(major[i].x - major[i - 1].x).toBeGreaterThanOrEqual(110 - 1e-9);
      }
    }
  });

  it("should put each label where its time falls", () => {
    const { major } = rulerTicks(5_000, 20_000, 1000, DAY);
    // 14:02:10 is 5 s into a 20 s view 1000 pixels wide.
    expect(major[0]).toEqual({ x: 0, label: "14:02:05" });
    expect(major[1]).toEqual({ x: 250, label: "14:02:10" });
  });

  it("should divide the space between labels evenly with small ticks", () => {
    const { major, minor } = rulerTicks(0, 90_000, 1200, DAY);
    const gap = minor[1] - minor[0];
    expect((major[1].x - major[0].x) / gap).toBeCloseTo(5, 9);
    for (const tick of major) {
      expect(minor.some((x) => Math.abs(x - tick.x) < 1e-6)).toBe(true);
    }
  });

  it("should split a step of two into quarters", () => {
    const { stepMs, minor } = rulerTicks(0, 20_000, 1000, DAY);
    expect(stepMs).toBe(5_000);
    const two = rulerTicks(0, 2_000, 120, DAY);
    expect(two.stepMs).toBe(2_000);
    expect(two.minor[1] - two.minor[0]).toBeCloseTo(120 / 4, 9);
    expect(minor.length).toBeGreaterThan(0);
  });
});

describe("elapsedLabel", () => {
  it("should write minutes and seconds for steps of a second or more", () => {
    expect(elapsedLabel(5_000, 1_000)).toBe("0:05");
    expect(elapsedLabel(90_000, 30_000)).toBe("1:30");
  });

  it("should add milliseconds for steps under a second", () => {
    expect(elapsedLabel(31_200, 100)).toBe("0:31.200");
  });

  it("should add hours once there are any", () => {
    expect(elapsedLabel(3_720_000, 60_000)).toBe("1:02:00");
  });

  it("should label a ruler from the recording's start when given no offset", () => {
    const { major } = rulerTicks(0, 20_000, 1000, 0, 110, elapsedLabel);
    expect(major.map((tick) => tick.label)).toEqual([
      "0:00",
      "0:05",
      "0:10",
      "0:15",
      "0:20",
    ]);
  });
});
