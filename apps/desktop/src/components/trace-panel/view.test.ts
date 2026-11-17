import { describe, expect, it } from "vitest";
import {
  apply,
  around,
  FramePacer,
  follow,
  formatSpan,
  keyGesture,
  MAX_SPAN_NS,
  MIN_SPAN_NS,
  pan,
  type Shown,
  type View,
  wheelGesture,
  wheelZoom,
  withSpan,
  zoom,
} from "./view";

const SECOND = 1e9;
const ns = (seconds: number) => BigInt(Math.round(seconds * SECOND));

/** A plot currently ending at `end` seconds, with data stored from 0 to 1,000 s. */
function shown(end: number, oldest = 0, newest = 1_000): Shown {
  return {
    endNs: ns(end),
    extent: { oldestNs: ns(oldest), newestNs: ns(newest) },
  };
}

const live = (spanSeconds: number): View => ({
  spanNs: spanSeconds * SECOND,
  endNs: null,
});
const paused = (spanSeconds: number, end: number): View => ({
  spanNs: spanSeconds * SECOND,
  endNs: ns(end),
});

describe("pan", () => {
  it("stops following and moves back in time when dragged to the right", () => {
    const view = pan(live(10), 0.5, shown(1_000));

    expect(view).toEqual(paused(10, 995));
  });

  it("moves by the dragged share of the window", () => {
    const view = pan(paused(100, 500), -0.25, shown(500));

    expect(view).toEqual(paused(100, 525));
  });

  it("keeps following when dragged towards the future from the live edge", () => {
    const view = pan(live(10), -0.5, shown(1_000));

    expect(view).toEqual(live(10));
  });

  it("stops just past the newest sample", () => {
    const view = pan(paused(10, 990), -5, shown(990));

    expect(view.endNs).toBe(ns(1_000) + BigInt(1));
  });

  it("keeps a tenth of the window over the oldest data", () => {
    const view = pan(paused(100, 500), 50, shown(500));

    expect(view.endNs).toBe(ns(10));
  });

  it("moves freely when nothing is known about the stored data", () => {
    const view = pan(paused(10, 500), 100, { endNs: ns(500), extent: null });

    expect(view).toEqual(paused(10, -500));
  });

  it("leaves the span alone", () => {
    expect(pan(live(10), 0.5, shown(1_000)).spanNs).toBe(10 * SECOND);
  });
});

describe("zoom", () => {
  it("keeps following when zoomed while live", () => {
    const view = zoom(live(10), 0.5, 0.2, shown(1_000));

    expect(view).toEqual(live(5));
  });

  it("keeps the time under the cursor where it is", () => {
    // Window 400 to 500 s; the cursor a quarter of the way along is at 425 s.
    const view = zoom(paused(100, 500), 0.5, 0.25, shown(500));

    // Half the span, with 425 s still a quarter of the way along: 412.5 to 462.5 s.
    expect(view).toEqual(paused(50, 462.5));
  });

  it("keeps the right edge fixed when the cursor is on it", () => {
    const view = zoom(paused(100, 500), 2, 1, shown(500));

    expect(view).toEqual(paused(200, 500));
  });

  it("keeps the span a whole number of nanoseconds, as the engine requires", () => {
    const view = zoom(live(10), 1 / 3, 0.5, shown(1_000));

    expect(Number.isInteger(view.spanNs)).toBe(true);
  });

  it("does not zoom in past the shortest span", () => {
    const view = zoom(live(MIN_SPAN_NS / SECOND), 0.001, 0.5, shown(1_000));

    expect(view.spanNs).toBe(MIN_SPAN_NS);
  });

  it("does not zoom out past the longest span", () => {
    const view = zoom(live(MAX_SPAN_NS / SECOND), 1_000, 0.5, shown(1_000));

    expect(view.spanNs).toBe(MAX_SPAN_NS);
  });

  it("stops just past the newest sample when zooming out would look beyond it", () => {
    const view = zoom(paused(10, 999), 10, 0, shown(999));

    expect(view.endNs).toBe(ns(1_000) + BigInt(1));
  });
});

describe("around", () => {
  it("shows the whole stretch with a quarter of its length each side", () => {
    expect(around(ns(100), ns(104), null)).toEqual({
      spanNs: 6 * SECOND,
      endNs: ns(105),
    });
  });

  it("does not run past the newest sample", () => {
    const view = around(ns(990), ns(999), shown(1_000));

    expect(view).toEqual({ spanNs: 13.5 * SECOND, endNs: ns(1_000) + 1n });
  });

  it("still shows the end of a stretch that runs past the newest sample", () => {
    const view = around(ns(990), ns(1_010), shown(1_000));

    expect(view.endNs).toBe(ns(1_015));
  });

  it("opens a stretch too short to show on the shortest window, in its middle", () => {
    const view = around(ns(100), ns(100) + 10n, null);

    expect(view).toEqual({
      spanNs: MIN_SPAN_NS,
      endNs: ns(100) + 10n + BigInt((MIN_SPAN_NS - 10) / 2),
    });
  });
});

describe("follow", () => {
  it("returns to the newest data and keeps the span", () => {
    expect(follow(paused(30, 400))).toEqual(live(30));
  });
});

describe("withSpan", () => {
  it("changes the span of a live view and keeps it live", () => {
    expect(withSpan(live(10), 60 * SECOND)).toEqual(live(60));
  });

  it("changes the span of a paused view and keeps its right edge", () => {
    expect(withSpan(paused(10, 400), 60 * SECOND)).toEqual(paused(60, 400));
  });

  it("holds the span within its limits", () => {
    expect(withSpan(live(10), 1).spanNs).toBe(MIN_SPAN_NS);
  });

  it("rounds the span to a whole number of nanoseconds", () => {
    expect(withSpan(live(10), 1_000_000.4).spanNs).toBe(1_000_000);
  });
});

describe("wheelZoom", () => {
  it("zooms out when the wheel moves down", () => {
    expect(wheelZoom(100, false)).toBeGreaterThan(1);
  });

  it("zooms in when the wheel moves up", () => {
    expect(wheelZoom(-100, false)).toBeLessThan(1);
  });

  it("undoes itself when the wheel moves back by the same amount", () => {
    expect(wheelZoom(40, false) * wheelZoom(-40, false)).toBeCloseTo(1);
  });

  it("responds more strongly to a pinch than to the same wheel movement", () => {
    expect(wheelZoom(10, true)).toBeGreaterThan(wheelZoom(10, false));
  });

  it("never more than doubles or halves the span in one movement", () => {
    expect([wheelZoom(1e6, false), wheelZoom(-1e6, false)]).toEqual([2, 0.5]);
  });
});

describe("wheelGesture", () => {
  const wheel = (
    deltaX: number,
    deltaY: number,
    keys: { ctrlKey?: boolean; metaKey?: boolean } = {},
  ) => ({ deltaX, deltaY, ctrlKey: false, metaKey: false, ...keys });

  it("leaves a plain up-or-down scroll alone, so the list of plots can scroll", () => {
    expect(wheelGesture(wheel(0, -100), 200, 800)).toBeNull();
  });

  it("zooms around the cursor when the control key is held, as a trackpad pinch reports", () => {
    expect(wheelGesture(wheel(0, -10, { ctrlKey: true }), 200, 800)).toEqual({
      kind: "zoom",
      factor: wheelZoom(-10, true),
      anchor: 0.25,
    });
  });

  it("zooms around the cursor when the command key is held", () => {
    expect(wheelGesture(wheel(0, -100, { metaKey: true }), 400, 800)).toEqual({
      kind: "zoom",
      factor: wheelZoom(-100, false),
      anchor: 0.5,
    });
  });

  it("pans towards later times when swiped to the right", () => {
    expect(wheelGesture(wheel(80, 5), 0, 800)).toEqual({
      kind: "pan",
      fraction: -0.1,
    });
  });

  it("pans towards earlier times when swiped to the left", () => {
    expect(wheelGesture(wheel(-200, 0), 0, 800)).toEqual({
      kind: "pan",
      fraction: 0.25,
    });
  });

  it("zooms rather than pans during a pinch, however the fingers drift", () => {
    expect(wheelGesture(wheel(50, 10, { ctrlKey: true }), 0, 800)?.kind).toBe(
      "zoom",
    );
  });
});

describe("keyGesture", () => {
  it.each([
    ["ArrowLeft", { kind: "pan", fraction: 0.1 }],
    ["ArrowRight", { kind: "pan", fraction: -0.1 }],
    ["+", { kind: "zoom", factor: 0.8, anchor: 0.5 }],
    ["=", { kind: "zoom", factor: 0.8, anchor: 0.5 }],
    ["-", { kind: "zoom", factor: 1.25, anchor: 0.5 }],
    ["End", { kind: "follow" }],
    ["l", { kind: "follow" }],
  ])("maps %s", (key, gesture) => {
    expect(keyGesture(key)).toEqual(gesture);
  });

  it("ignores keys it has no use for", () => {
    expect(keyGesture("a")).toBeNull();
  });
});

describe("apply", () => {
  it("pans for a pan gesture", () => {
    const gesture = { kind: "pan", fraction: 0.5 } as const;

    expect(apply(live(10), gesture, shown(1_000))).toEqual(paused(10, 995));
  });

  it("zooms for a zoom gesture", () => {
    const gesture = { kind: "zoom", factor: 0.5, anchor: 1 } as const;

    expect(apply(paused(100, 500), gesture, shown(500))).toEqual(
      paused(50, 500),
    );
  });

  it("follows for a follow gesture", () => {
    expect(apply(paused(10, 500), { kind: "follow" }, shown(500))).toEqual(
      live(10),
    );
  });
});

describe("formatSpan", () => {
  it.each([
    [100_000, "100 µs"],
    [1_500_000, "1.5 ms"],
    [250e6, "250 ms"],
    [1e9, "1 s"],
    [12.34e9, "12.3 s"],
    [60e9, "1 min"],
    [300e9, "5 min"],
    [90 * 60e9, "1.5 h"],
    [24 * 3600e9, "24 h"],
  ])("writes %d ns as %s", (spanNs, text) => {
    expect(formatSpan(spanNs)).toBe(text);
  });
});

describe("FramePacer", () => {
  it("asks for a frame the first time", () => {
    expect(new FramePacer().shouldRequest("a", false)).toBe(true);
  });

  it("does not ask again while a request is in flight", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", true);

    expect(pacer.shouldRequest("a", true)).toBe(false);
  });

  it("asks again after each reply while following", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", true);
    pacer.replied();

    expect(pacer.shouldRequest("a", true)).toBe(true);
  });

  it("does not ask again for a paused view it has already been given", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", false);
    pacer.replied();

    expect(pacer.shouldRequest("a", false)).toBe(false);
  });

  it("asks again when a paused view changes", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", false);
    pacer.replied();

    expect(pacer.shouldRequest("b", false)).toBe(true);
  });

  it("asks for the newest view once a reply to an older one arrives", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", false);
    const whileWaiting = pacer.shouldRequest("b", false);
    pacer.replied();

    expect([whileWaiting, pacer.shouldRequest("b", false)]).toEqual([
      false,
      true,
    ]);
  });

  it("asks for nothing more when a request is never answered", () => {
    const pacer = new FramePacer();
    pacer.shouldRequest("a", true);

    expect([
      pacer.shouldRequest("a", true),
      pacer.shouldRequest("b", false),
    ]).toEqual([false, false]);
  });
});
