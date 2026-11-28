import { describe, expect, it } from "vitest";
import {
  density,
  envelope,
  filmstrip,
  latestAt,
  lowerBound,
  rateAt,
  rateCurve,
} from "./columns";

describe("lowerBound", () => {
  const times = [0, 10, 10, 20, 30];

  it("should find the first time at or after the one asked for", () => {
    expect(lowerBound(times, 10)).toBe(1);
    expect(lowerBound(times, 11)).toBe(3);
  });

  it("should give the end when every time is earlier", () => {
    expect(lowerBound(times, 99)).toBe(5);
  });

  it("should search only the part it is given", () => {
    expect(lowerBound(times, 0, 2, 4)).toBe(2);
  });
});

describe("envelope", () => {
  const times = [0, 2, 4, 6, 8, 10, 12];
  const values = [5, 1, 9, 3, 4, 7, 2];
  const cols = { startMs: 0, msPerColumn: 5, columns: 3 };

  it("should hold the lowest, highest, first and last value of each column", () => {
    const env = envelope(times, values, 0, times.length - 1, cols);
    expect(Array.from(env.min)).toEqual([1, 3, 2]);
    expect(Array.from(env.max)).toEqual([9, 4, 7]);
    expect(Array.from(env.first)).toEqual([5, 3, 7]);
    expect(Array.from(env.last)).toEqual([9, 4, 2]);
  });

  it("should leave a column with no message empty", () => {
    const env = envelope([0, 11], [1, 2], 0, 1, cols);
    expect(Array.from(env.min)).toEqual([1, Number.NaN, 2]);
  });

  it("should count only the messages of the clip it is given", () => {
    const env = envelope(times, values, 3, 4, cols);
    expect(Array.from(env.max)).toEqual([Number.NaN, 4, Number.NaN]);
  });

  it("should leave out messages outside the columns", () => {
    const env = envelope(times, values, 0, times.length - 1, {
      startMs: 3,
      msPerColumn: 4,
      columns: 2,
    });
    expect(Array.from(env.min)).toEqual([3, 4]);
    expect(Array.from(env.max)).toEqual([9, 7]);
  });
});

describe("density", () => {
  it("should count the messages in each column", () => {
    const counts = density([0, 1, 2, 7, 12, 13], 0, 5, {
      startMs: 0,
      msPerColumn: 5,
      columns: 3,
    });
    expect(Array.from(counts)).toEqual([3, 1, 2]);
  });
});

describe("latestAt", () => {
  const times = [100, 200, 300];

  it("should find the message at the time asked for", () => {
    expect(latestAt(times, 200)).toBe(1);
  });

  it("should find the last message before the time asked for", () => {
    expect(latestAt(times, 299)).toBe(1);
  });

  it("should be -1 before the first message", () => {
    expect(latestAt(times, 99)).toBe(-1);
  });
});

describe("rateAt", () => {
  it("should count the messages in the second up to the time asked for", () => {
    const times = [0, 100, 600, 1_100, 1_500, 2_000];
    expect(rateAt(times, 1_500)).toBe(3);
  });
});

describe("filmstrip", () => {
  it("should start the first frame at the clip's first message", () => {
    expect(filmstrip(1_000, 2_000, 0, 5_000, 300)).toEqual([
      1_000, 1_300, 1_600, 1_900,
    ]);
  });

  it("should give only the frames that show in the view", () => {
    expect(filmstrip(1_000, 9_000, 2_000, 3_000, 300)).toEqual([
      1_900, 2_200, 2_500, 2_800,
    ]);
  });

  it("should keep each frame on the same time however far the view is panned", () => {
    const before = filmstrip(0, 60_000, 10_000, 20_000, 450);
    const after = filmstrip(0, 60_000, 12_345, 22_345, 450);
    const shared = after.filter((t) => t <= before[before.length - 1]);
    expect(before).toEqual(expect.arrayContaining(shared));
    expect(shared.length).toBeGreaterThan(10);
  });

  it("should give nothing for a clip outside the view", () => {
    expect(filmstrip(5_000, 6_000, 0, 4_000, 100)).toEqual([]);
  });
});

describe("rateCurve", () => {
  /** A message every 100 ms for 10 s, with only one in five from 4 s to 6 s. */
  const times: number[] = [];
  for (let t = 0; t < 10_000; t += 100) {
    if (t < 4_000 || t >= 6_000 || t % 500 === 0) times.push(t);
  }
  const run = {
    first: 0,
    last: times.length - 1,
    startMs: 0,
    endMs: times[times.length - 1],
  };
  const rates = rateCurve(
    times,
    run,
    { startMs: 0, msPerColumn: 100, columns: 100 },
    800,
  );

  it("should read a steady topic's rate", () => {
    expect(rates[20]).toBeCloseTo(10, 0);
    expect(rates[80]).toBeCloseTo(10, 0);
  });

  it("should dip where messages were thinned", () => {
    // One message in five got through: the window sees one or two of them.
    expect(rates[50]).toBeGreaterThan(1);
    expect(rates[50]).toBeLessThan(3);
  });

  it("should not fade at the ends of the run", () => {
    expect(rates[0]).toBeGreaterThan(9);
    expect(rates[98]).toBeGreaterThan(9);
  });

  it("should leave columns outside the run at zero", () => {
    const later = rateCurve(
      times,
      run,
      { startMs: 20_000, msPerColumn: 100, columns: 3 },
      800,
    );
    expect(Array.from(later)).toEqual([0, 0, 0]);
  });
});
