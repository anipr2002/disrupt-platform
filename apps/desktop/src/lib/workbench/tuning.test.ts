import { describe, expect, it } from "vitest";
import type { StepRun } from "@/lib/datalink/client";
import { SERIES_COLORS } from "./palette";
import {
  chartScales,
  gainText,
  isSampled,
  measureTexts,
  parseGain,
  parseGains,
  pathOf,
  RUNS_KEPT,
  type Run,
  readingWords,
  sameGains,
  withRun,
} from "./tuning";

function step(change: Partial<StepRun> = {}): StepRun {
  return {
    fromNs: 0n,
    heldMs: 2000,
    target: 60,
    speeds: [
      [-200, 0],
      [0, 0],
      [500, 54],
      [2000, 60],
    ],
    riseMs: 512.4,
    overshoot: 0.045,
    settlingMs: 820.6,
    steadyError: -0.3,
    sampled: false,
    ...change,
  };
}

const gains = { p: 0.09, i: 0.6, d: 0 };

describe("withRun", () => {
  it("puts the newest run first, numbered on from the last", () => {
    const runs = withRun(withRun([], gains, step()), gains, step());

    expect(runs.map((r) => r.number)).toEqual([2, 1]);
  });

  it(`keeps only the newest ${RUNS_KEPT}`, () => {
    let runs: Run[] = [];
    for (let n = 0; n < RUNS_KEPT + 2; n++) runs = withRun(runs, gains, step());

    expect(runs.map((r) => r.number)).toEqual([6, 5, 4, 3]);
  });

  it("gives a run its colour once, so it keeps it as others go", () => {
    let runs: Run[] = [];
    for (let n = 0; n < RUNS_KEPT + 1; n++) runs = withRun(runs, gains, step());

    expect(runs.map((r) => r.color)).toEqual([
      SERIES_COLORS[4],
      SERIES_COLORS[3],
      SERIES_COLORS[2],
      SERIES_COLORS[1],
    ]);
  });
});

describe("parseGain", () => {
  it("reads a number", () => {
    expect(parseGain(" 0.09 ")).toBe(0.09);
  });

  it.each(["", "abc", "-1", "Infinity"])("refuses %j", (text) => {
    expect(parseGain(text)).toBeNull();
  });
});

describe("parseGains", () => {
  it("reads all three", () => {
    expect(parseGains({ p: "0.1", i: "0.5", d: "0" })).toEqual({
      p: 0.1,
      i: 0.5,
      d: 0,
    });
  });

  it("refuses all three when one is not a gain", () => {
    expect(parseGains({ p: "0.1", i: "x", d: "0" })).toBeNull();
  });
});

describe("sameGains", () => {
  it("tells gains that differ in one term apart", () => {
    expect(sameGains(gains, { ...gains, d: 0.01 })).toBe(false);
  });
});

describe("gainText", () => {
  it("drops the float digits a computed gain trails", () => {
    expect(gainText(0.08963676107431282)).toBe("0.0896368");
  });
});

describe("measureTexts", () => {
  it("gives each measure in the unit its heading names", () => {
    expect(measureTexts(step())).toEqual({
      rise: "512",
      overshoot: "4.5",
      settling: "821",
      steadyError: "−0.30",
    });
  });

  it("gives a dash for a speed that never rose or settled", () => {
    const texts = measureTexts(step({ riseMs: null, settlingMs: null }));

    expect([texts.rise, texts.settling]).toEqual(["–", "–"]);
  });

  it("writes no minus sign on an error that rounds to zero", () => {
    expect(measureTexts(step({ steadyError: -0.001 })).steadyError).toBe(
      "0.00",
    );
  });
});

describe("chartScales", () => {
  const scales = chartScales([step()], 200, 100);

  it("puts the first speed at the left and the last at the right", () => {
    expect([scales.x(-200), scales.x(2000)]).toEqual([0, 200]);
  });

  it("puts no speed at the bottom", () => {
    expect(scales.y(0)).toBe(100);
  });

  it("leaves a tenth of room above the highest speed or target", () => {
    expect(scales.rpm[1]).toBeCloseTo(66);
  });

  it("goes below zero for a step backwards", () => {
    expect(
      chartScales([step({ target: -60, speeds: [[0, -60]] })], 1, 1).rpm[0],
    ).toBe(-60);
  });
});

describe("pathOf", () => {
  it("draws a line through every speed", () => {
    const scales = chartScales([step()], 200, 100);

    expect(pathOf(step().speeds, scales).split(" L").length).toBe(4);
  });
});

describe("readingWords", () => {
  const sampling = {
    service: "sampler",
    components: ["motor1", "enc1"],
    rateHz: 1000,
    dropped: 0,
  };

  it("says a sampled motor is read and timed on the machine", () => {
    expect(readingWords(sampling, "motor1")).toBe(
      "Sampled on the machine 1,000 times a second, and timed there.",
    );
  });

  it("says a motor this app reads is read and timed here, and what that blurs", () => {
    expect(readingWords(sampling, "motor2")).toBe(
      "Read by this app 50 times a second, and timed here, which blurs a rise faster than about 0.1 s.",
    );
  });

  it("says the same with no sampler on the machine", () => {
    expect(readingWords(null, "motor1")).toMatch(/^Read by this app/);
  });
});

describe("isSampled", () => {
  it("is true only for a motor the sampler reads", () => {
    const sampling = {
      service: "sampler",
      components: ["motor1"],
      rateHz: 1000,
      dropped: 0,
    };
    expect([
      isSampled(sampling, "motor1"),
      isSampled(sampling, "motor2"),
      isSampled(null, "motor1"),
    ]).toEqual([true, false, false]);
  });
});
