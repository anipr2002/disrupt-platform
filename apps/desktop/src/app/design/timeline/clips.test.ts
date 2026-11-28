import { describe, expect, it } from "vitest";
import { gapsBetween, overlaps, splitIntoClips, usualPeriod } from "./clips";

/** Messages every `period` ms from `from` up to but not including `to`. */
function every(period: number, from: number, to: number): number[] {
  const times: number[] = [];
  for (let t = from; t < to; t += period) times.push(t);
  return times;
}

describe("usualPeriod", () => {
  it("should be the median wait, so a dropout does not move it", () => {
    const times = [...every(10, 0, 100), ...every(10, 2_000, 2_100)];
    expect(usualPeriod(times)).toBe(10);
  });

  it("should average the two middle waits when there is an even number", () => {
    expect(usualPeriod([0, 10, 30, 60, 100])).toBe(25);
  });

  it("should be NaN with fewer than two messages", () => {
    expect(usualPeriod([5])).toBeNaN();
  });
});

describe("splitIntoClips", () => {
  it("should give nothing for no messages", () => {
    expect(splitIntoClips([])).toEqual([]);
  });

  it("should give one clip for a topic that never went quiet", () => {
    const times = every(33, 0, 1_000);
    expect(splitIntoClips(times)).toEqual([
      { first: 0, last: times.length - 1, startMs: 0, endMs: 990 },
    ]);
  });

  it("should end a clip at the last message before a dropout and start the next at the first after it", () => {
    const before = every(33, 0, 24_800);
    const after = every(33, 27_100, 30_000);
    const clips = splitIntoClips([...before, ...after]);

    expect(clips).toHaveLength(2);
    expect(clips[0].endMs).toBe(before[before.length - 1]);
    expect(clips[1].startMs).toBe(after[0]);
    expect(clips[1].first).toBe(before.length);
  });

  it("should not split at a wait of a few periods, which is jitter", () => {
    const times = [0, 10, 20, 30, 70, 80, 90];
    expect(splitIntoClips(times)).toHaveLength(1);
  });

  it("should split at a wait just over five periods but not at exactly five", () => {
    expect(splitIntoClips([0, 10, 20, 30, 80, 90, 100])).toHaveLength(1);
    expect(splitIntoClips([0, 10, 20, 30, 81, 91, 101])).toHaveLength(2);
  });

  it("should not split an irregular topic at waits shorter than its minimum gap", () => {
    const log = [0, 900, 4_000, 4_200, 9_000];
    expect(splitIntoClips(log, { minGapMs: 6_000 })).toHaveLength(1);
  });

  it("should end a clip at a known break even when the wait is too short to count", () => {
    const log = [0, 900, 1_800, 2_700, 3_600];
    const clips = splitIntoClips(log, {
      minGapMs: 10_000,
      breaks: [{ startMs: 2_000, endMs: 2_500 }],
    });
    expect(clips.map((clip) => [clip.startMs, clip.endMs])).toEqual([
      [0, 1_800],
      [2_700, 3_600],
    ]);
  });

  it("should keep a lone message as a clip of no length", () => {
    const times = [...every(10, 0, 100), 5_000, ...every(10, 9_000, 9_100)];
    const clips = splitIntoClips(times);
    expect(clips[1]).toEqual({
      first: 10,
      last: 10,
      startMs: 5_000,
      endMs: 5_000,
    });
  });
});

describe("gapsBetween", () => {
  it("should run from the end of one clip to the start of the next", () => {
    const clips = splitIntoClips([0, 10, 20, 500, 510, 900, 910]);
    expect(gapsBetween(clips)).toEqual([
      { startMs: 20, endMs: 500 },
      { startMs: 510, endMs: 900 },
    ]);
  });
});

describe("overlaps", () => {
  it("should be true for stretches that share time and false for ones that only touch", () => {
    expect(overlaps({ startMs: 0, endMs: 10 }, { startMs: 5, endMs: 20 })).toBe(
      true,
    );
    expect(
      overlaps({ startMs: 0, endMs: 10 }, { startMs: 10, endMs: 20 }),
    ).toBe(false);
  });
});
