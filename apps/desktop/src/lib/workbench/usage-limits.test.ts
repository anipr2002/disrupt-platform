import { describe, expect, it } from "vitest";
import {
  AGENT_NAMES,
  pace,
  percentLeft,
  planWords,
  resetsIn,
  timeLeftFraction,
} from "./usage-limits";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

describe("percentLeft", () => {
  it("gives what is left of a hundred", () => {
    expect(percentLeft(42)).toBe(58);
  });

  it("rounds down, so a window nearly spent never reads as having more", () => {
    expect(percentLeft(99.6)).toBe(0);
    expect(percentLeft(0.4)).toBe(99);
  });

  it("does not let floating point take a whole percent away", () => {
    expect(percentLeft(42.00000000001)).toBe(58);
    expect(percentLeft(42.01)).toBe(57);
  });

  it("keeps within nought and a hundred", () => {
    expect(percentLeft(130)).toBe(0);
    expect(percentLeft(-5)).toBe(100);
    expect(percentLeft(Number.NaN)).toBe(0);
  });
});

describe("timeLeftFraction", () => {
  it("gives the share of the window still to run", () => {
    const window = { resetsMs: 3 * HOUR, lengthMs: 5 * HOUR };
    expect(timeLeftFraction(window, HOUR)).toBeCloseTo(0.4);
  });

  it("is nought once the window has reset, and one at most", () => {
    const window = { resetsMs: HOUR, lengthMs: HOUR };
    expect(timeLeftFraction(window, 2 * HOUR)).toBe(0);
    expect(timeLeftFraction(window, -HOUR)).toBe(1);
  });

  it("is null when the agent did not say when or how long", () => {
    expect(timeLeftFraction({ resetsMs: null, lengthMs: HOUR }, 0)).toBeNull();
    expect(timeLeftFraction({ resetsMs: HOUR, lengthMs: null }, 0)).toBeNull();
    expect(timeLeftFraction({ resetsMs: HOUR, lengthMs: 0 }, 0)).toBeNull();
  });
});

describe("resetsIn", () => {
  it("gives hours and minutes under a day", () => {
    expect(resetsIn(2 * HOUR + 11 * MINUTE, 0)).toBe("2h 11m");
  });

  it("gives days and hours over a day", () => {
    expect(resetsIn(DAY + 3 * HOUR + 59 * MINUTE, 0)).toBe("1d 3h");
  });

  it("gives minutes alone under an hour", () => {
    expect(resetsIn(45 * MINUTE, 0)).toBe("45m");
  });

  it("counts a part-minute as a whole one", () => {
    expect(resetsIn(1, 0)).toBe("1m");
    expect(resetsIn(59 * MINUTE + 1, 0)).toBe("1h 0m");
  });

  it("says now once the time has passed", () => {
    expect(resetsIn(0, 0)).toBe("now");
    expect(resetsIn(0, MINUTE)).toBe("now");
  });
});

describe("planWords", () => {
  it("capitalises the plan's name", () => {
    expect(planWords("team")).toBe("Team");
    expect(planWords("plus")).toBe("Plus");
  });

  it("is null for no plan", () => {
    expect(planWords(null)).toBeNull();
    expect(planWords(" ")).toBeNull();
  });
});

describe("AGENT_NAMES", () => {
  it("names both agents as their makers do", () => {
    expect(AGENT_NAMES).toEqual({ claude: "Claude Code", codex: "Codex" });
  });
});

describe("pace", () => {
  it("should call a window with nothing left spent", () => {
    expect(pace(0, 0.5)).toBe("spent");
  });

  it("should call a window short when less of its usage is left than of its time", () => {
    expect(pace(22, 0.28)).toBe("short");
  });

  it("should call a window enough when its usage outlasts its time", () => {
    expect(pace(81, 0.72)).toBe("enough");
  });

  it("should call a window enough when usage and time are left in equal share", () => {
    expect(pace(50, 0.5)).toBe("enough");
  });

  it("should call a window enough when its length is not known", () => {
    expect(pace(5, null)).toBe("enough");
  });
});
