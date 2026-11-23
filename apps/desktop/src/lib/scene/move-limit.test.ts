import { describe, expect, it, vi } from "vitest";
import {
  type LimitLink,
  type MoveLimit,
  MoveLimits,
  OUT_OF_RANGE,
  parseSpeed,
  speedText,
} from "./move-limit";

const TEN: MoveLimit = { speedDegS: 10, accelDegS2: 20 };

function link(overrides: Partial<LimitLink> = {}): LimitLink {
  return {
    moveLimit: vi.fn(async () => TEN),
    setMoveLimit: vi.fn(async (speed: number) => ({
      speedDegS: speed,
      accelDegS2: speed * 2,
    })),
    ...overrides,
  };
}

describe("parseSpeed", () => {
  it("takes a whole or decimal speed in range", () => {
    expect(parseSpeed("10")).toBe(10);
    expect(parseSpeed(" 12.5 ")).toBe(12.5);
    expect(parseSpeed("0.1")).toBe(0.1);
    expect(parseSpeed("180")).toBe(180);
  });

  it("refuses a speed out of range", () => {
    expect(parseSpeed("0")).toBe(OUT_OF_RANGE);
    expect(parseSpeed("0.05")).toBe(OUT_OF_RANGE);
    expect(parseSpeed("181")).toBe(OUT_OF_RANGE);
  });

  it("refuses what is not a plain number", () => {
    for (const typed of ["", "-5", "fast", "1e2", "10 deg", "Infinity"])
      expect(parseSpeed(typed)).toBe(OUT_OF_RANGE);
  });
});

describe("speedText", () => {
  it("writes a speed exactly as set", () => {
    expect(speedText(10)).toBe("10");
    expect(speedText(12.5)).toBe("12.5");
    expect(speedText(0.1)).toBe("0.1");
  });
});

describe("MoveLimits", () => {
  it("knows no limit until the engine says", async () => {
    const limits = new MoveLimits();
    expect(limits.current()).toEqual({ limit: null, problem: null });

    await limits.load(link());

    expect(limits.current()).toEqual({ limit: TEN, problem: null });
  });

  it("says why the limit could not be read", async () => {
    const limits = new MoveLimits();

    await limits.load(
      link({
        moveLimit: async () => {
          throw new Error("not connected to a machine");
        },
      }),
    );

    expect(limits.current()).toEqual({
      limit: null,
      problem: "Not connected to a machine.",
    });
  });

  it("sets a speed typed and keeps the engine's answer", async () => {
    const limits = new MoveLimits();
    const engine = link();
    await limits.load(engine);

    const set = await limits.change(engine, "25");

    expect(set).toBe(true);
    expect(engine.setMoveLimit).toHaveBeenCalledWith(25);
    expect(limits.current().limit).toEqual({ speedDegS: 25, accelDegS2: 50 });
  });

  it("keeps the limit and says why when a speed typed is out of range", async () => {
    const limits = new MoveLimits();
    const engine = link();
    await limits.load(engine);

    const set = await limits.change(engine, "500");

    expect(set).toBe(false);
    expect(engine.setMoveLimit).not.toHaveBeenCalled();
    expect(limits.current()).toEqual({ limit: TEN, problem: OUT_OF_RANGE });
  });

  it("keeps the limit and says why when the engine refuses", async () => {
    const limits = new MoveLimits();
    const engine = link({
      setMoveLimit: async () => {
        throw new Error("not connected to a machine");
      },
    });
    await limits.load(engine);

    await limits.change(engine, "20");

    expect(limits.current()).toEqual({
      limit: TEN,
      problem: "Not connected to a machine.",
    });
  });

  it("never shows an older answer over a newer one", async () => {
    const limits = new MoveLimits();
    let answerSlow: (limit: MoveLimit) => void = () => {};
    const slow = new Promise<MoveLimit>((resolve) => {
      answerSlow = resolve;
    });
    const loading = limits.load(link({ moveLimit: () => slow }));

    await limits.change(link(), "30");
    answerSlow(TEN);
    await loading;

    expect(limits.current().limit?.speedDegS).toBe(30);
  });

  it("tells listeners when the limit changes", async () => {
    const limits = new MoveLimits();
    const heard = vi.fn();
    limits.subscribe(heard);

    await limits.load(link());

    expect(heard).toHaveBeenCalled();
  });

  it("forgets a problem once asked to", async () => {
    const limits = new MoveLimits();
    const engine = link();
    await limits.load(engine);
    await limits.change(engine, "nope");

    limits.clearProblem();

    expect(limits.current()).toEqual({ limit: TEN, problem: null });
  });
});
