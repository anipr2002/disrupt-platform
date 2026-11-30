import { describe, expect, it } from "vitest";
import { DEFAULT_PLOT, DEFAULT_WINDOW_NS, plotWindow } from "./config";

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
    });
  });

  it("shows the following width up to the cursor on a recording when one is set", () => {
    expect(
      plotWindow(
        { spanNs: 5e9, endNs: null },
        { ...DEFAULT_PLOT, followingViewWidth: 5 },
        recording,
      ),
    ).toEqual({ spanNs: 5e9, t1Ns: 130n * S, whole: false });
  });

  it("shows the window up to the newest while live, with or without a width", () => {
    const live = { live: true, nowNs: 130n * S, range: null };
    expect(plotWindow(following, DEFAULT_PLOT, live)).toEqual({
      spanNs: DEFAULT_WINDOW_NS,
      t1Ns: null,
      whole: false,
    });
  });

  it("shows where it was moved to by hand, on a recording too", () => {
    expect(
      plotWindow({ spanNs: 2e9, endNs: 120n * S }, DEFAULT_PLOT, recording),
    ).toEqual({ spanNs: 2e9, t1Ns: 120n * S, whole: false });
  });

  it("shows the window up to the cursor while a recording's length is not known", () => {
    expect(
      plotWindow(following, DEFAULT_PLOT, { ...recording, range: null }),
    ).toEqual({ spanNs: DEFAULT_WINDOW_NS, t1Ns: 130n * S, whole: false });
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
