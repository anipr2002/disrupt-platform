import { describe, expect, it } from "vitest";
import {
  DEFAULT_PLOT,
  DEFAULT_WINDOW_NS,
  goneBefore,
  keptAfter,
  MIN_LIVE_SPAN_NS,
  plotWindow,
} from "./config";

const S = 1_000_000_000n;
/** A recording of a minute, from 100 s to 160 s, with the cursor at 130 s. */
const recording = {
  live: false,
  nowNs: 130n * S,
  range: { startNs: 100n * S, endNs: 160n * S },
};
const following = { spanNs: DEFAULT_WINDOW_NS, endNs: null };

describe("plotWindow", () => {
  it("shows a recording whole when the layout gives no following width", () => {
    expect(plotWindow(following, DEFAULT_PLOT, recording)).toEqual({
      spanNs: 60e9 + 1,
      t1Ns: 160n * S + 1n,
      whole: true,
      all: false,
    });
  });

  it("shows the following width up to the cursor on a recording when one is set", () => {
    expect(
      plotWindow(
        { spanNs: 5e9, endNs: null },
        { ...DEFAULT_PLOT, followingViewWidth: 5 },
        recording,
      ),
    ).toEqual({ spanNs: 5e9, t1Ns: 130n * S, whole: false, all: false });
  });

  /** Live, with the engine holding 100 s to 400 s of the plot's series. */
  const live = {
    live: true,
    nowNs: 400n * S,
    range: null,
    held: { oldestNs: 100n * S, newestNs: 400n * S },
  };

  it("shows everything held while live when the layout gives no following width", () => {
    expect(plotWindow(following, DEFAULT_PLOT, live)).toEqual({
      spanNs: 300e9 + 1,
      t1Ns: null,
      whole: false,
      all: true,
    });
  });

  it("shows the following width up to the newest while live when one is set", () => {
    expect(
      plotWindow(
        { spanNs: 5e9, endNs: null },
        { ...DEFAULT_PLOT, followingViewWidth: 5 },
        live,
      ),
    ).toEqual({ spanNs: 5e9, t1Ns: null, whole: false, all: false });
  });

  it("shows the usual window while live until the engine says what it holds", () => {
    expect(
      plotWindow(following, DEFAULT_PLOT, { ...live, held: null }),
    ).toEqual({
      spanNs: DEFAULT_WINDOW_NS,
      t1Ns: null,
      whole: false,
      all: false,
    });
  });

  it("shows at least a second while live when it holds less", () => {
    const one = { oldestNs: 400n * S, newestNs: 400n * S };
    expect(
      plotWindow(following, DEFAULT_PLOT, { ...live, held: one }),
    ).toMatchObject({ spanNs: MIN_LIVE_SPAN_NS, t1Ns: null, all: true });
  });

  it("shows where it was moved to by hand while live, not everything held", () => {
    expect(
      plotWindow({ spanNs: 2e9, endNs: 380n * S }, DEFAULT_PLOT, live),
    ).toEqual({ spanNs: 2e9, t1Ns: 380n * S, whole: false, all: false });
  });

  it("shows where it was moved to by hand, on a recording too", () => {
    expect(
      plotWindow({ spanNs: 2e9, endNs: 120n * S }, DEFAULT_PLOT, recording),
    ).toEqual({ spanNs: 2e9, t1Ns: 120n * S, whole: false, all: false });
  });

  it("shows the window up to the cursor while a recording's length is not known", () => {
    expect(
      plotWindow(following, DEFAULT_PLOT, { ...recording, range: null }),
    ).toEqual({
      spanNs: DEFAULT_WINDOW_NS,
      t1Ns: 130n * S,
      whole: false,
      all: false,
    });
  });

  it("takes no following width from a layout's zero or text", () => {
    for (const followingViewWidth of [0, -3, Number.NaN]) {
      expect(
        plotWindow(
          following,
          { ...DEFAULT_PLOT, followingViewWidth },
          recording,
        ).whole,
      ).toBe(true);
    }
  });
});

describe("keptAfter and goneBefore", () => {
  const held = (oldest: bigint) => ({
    oldestNs: oldest * S,
    newestNs: 900n * S,
  });

  it("should say nothing is gone while the oldest sample held stays", () => {
    let kept = keptAfter(null, "3,4", held(100n));
    kept = keptAfter(kept, "3,4", held(100n));
    expect(goneBefore(kept)).toBeNull();
  });

  it("should say what is gone once the oldest sample held moves on", () => {
    let kept = keptAfter(null, "3,4", held(100n));
    kept = keptAfter(kept, "3,4", held(160n));
    expect(goneBefore(kept)).toBe(160n * S);
  });

  it("should start again for other series", () => {
    let kept = keptAfter(null, "3,4", held(100n));
    kept = keptAfter(kept, "3,4", held(160n));
    kept = keptAfter(kept, "5", held(300n));
    expect(goneBefore(kept)).toBeNull();
  });

  it("should keep what it saw through a frame that holds nothing", () => {
    let kept = keptAfter(null, "3", held(100n));
    kept = keptAfter(kept, "3", held(160n));
    kept = keptAfter(kept, "3", null);
    expect(goneBefore(kept)).toBe(160n * S);
    expect(keptAfter(null, "3", null)).toBeNull();
  });
});
