import { describe, expect, it } from "vitest";
import {
  BIG_STEP_NS,
  behindText,
  clampMoment,
  moved,
  played,
  positionOf,
  STEP_NS,
  stripKey,
  timeAtPosition,
  viewAt,
} from "./time-strip";

const S = 1_000_000_000n;
const extent = { oldestNs: 100n * S, newestNs: 110n * S };
const live = { spanNs: 10e9, endNs: null };

describe("the track", () => {
  it("should place a moment across the track and read it back", () => {
    expect(positionOf(105n * S, extent)).toBe(0.5);
    expect(timeAtPosition(0.25, extent)).toBe(102n * S + S / 2n);
  });

  it("should keep a position on the track", () => {
    expect(positionOf(90n * S, extent)).toBe(0);
    expect(positionOf(120n * S, extent)).toBe(1);
    expect(timeAtPosition(-1, extent)).toBe(extent.oldestNs);
  });

  it("should put everything at the end of a track with no length", () => {
    expect(positionOf(5n, { oldestNs: 5n, newestNs: 5n })).toBe(1);
  });
});

describe("clampMoment and viewAt", () => {
  it("should keep a moment within what the engine holds, newest included", () => {
    expect(clampMoment(50n * S, extent)).toBe(extent.oldestNs);
    expect(clampMoment(200n * S, extent)).toBe(extent.newestNs + 1n);
    expect(clampMoment(200n * S, null)).toBe(200n * S);
  });

  it("should end the view at the moment and keep its span", () => {
    expect(viewAt(live, 104n * S, extent)).toEqual({
      spanNs: 10e9,
      endNs: 104n * S,
    });
  });
});

describe("stripKey", () => {
  it("should step a tenth of a second, a second with Shift", () => {
    expect(stripKey("ArrowLeft", false)).toEqual({ kind: "by", ns: -STEP_NS });
    expect(stripKey("ArrowRight", true)).toEqual({
      kind: "by",
      ns: BIG_STEP_NS,
    });
  });

  it("should go to the oldest sample with Home and live with End", () => {
    expect(stripKey("Home", false)).toEqual({ kind: "oldest" });
    expect(stripKey("End", false)).toEqual({ kind: "live" });
    expect(stripKey("a", false)).toBeNull();
  });
});

describe("moved", () => {
  it("should step back from live data, pausing there", () => {
    expect(
      moved(live, { kind: "by", ns: -STEP_NS }, extent.newestNs + 1n, extent),
    ).toEqual({ spanNs: 10e9, endNs: extent.newestNs + 1n - STEP_NS });
  });

  it("should not step on from live data", () => {
    expect(moved(live, { kind: "by", ns: STEP_NS }, 110n * S, extent)).toBe(
      live,
    );
  });

  it("should follow live data again when stepped past the newest sample", () => {
    const paused = { spanNs: 10e9, endNs: 110n * S - 1n };
    expect(moved(paused, { kind: "by", ns: S }, paused.endNs, extent)).toEqual(
      live,
    );
  });

  it("should go to the oldest sample and back to live", () => {
    const paused = { spanNs: 10e9, endNs: 105n * S };
    expect(moved(paused, { kind: "oldest" }, 105n * S, extent).endNs).toBe(
      extent.oldestNs,
    );
    expect(moved(paused, { kind: "live" }, 105n * S, extent)).toEqual(live);
  });
});

describe("played", () => {
  it("should move the moment on with the clock", () => {
    expect(played({ spanNs: 10e9, endNs: 105n * S }, S / 2n, extent)).toEqual({
      spanNs: 10e9,
      endNs: 105n * S + S / 2n,
    });
  });

  it("should follow live data once it reaches the newest sample", () => {
    expect(played({ spanNs: 10e9, endNs: 109n * S }, 2n * S, extent)).toEqual(
      live,
    );
  });
});

describe("behindText", () => {
  it("should say how far behind the newest sample the moment is", () => {
    expect(behindText(105n * S, 110n * S)).toBe("−5.00 s");
    expect(behindText(110n * S + 1n, 110n * S)).toBe("0.00 s");
  });
});
