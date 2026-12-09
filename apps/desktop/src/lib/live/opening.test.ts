import { afterEach, describe, expect, it, vi } from "vitest";
import {
  busyNow,
  FILL_MS,
  LEAST_SHOWN_MS,
  liftAfterMs,
  MOST_MS,
  onBusy,
  openingName,
  openingPhase,
  resetBusy,
  SETTLE_MS,
  setBusy,
} from "./opening";

describe("openingPhase", () => {
  it("is opening while the engine reads the recording's index", () => {
    expect(
      openingPhase({
        openedMs: null,
        nowMs: 5_000,
        busy: 0,
        quietSinceMs: null,
      }),
    ).toBe("opening");
  });

  it("is reading while a panel says it is reading", () => {
    expect(
      openingPhase({
        openedMs: 100,
        nowMs: 5_000,
        busy: 1,
        quietSinceMs: null,
      }),
    ).toBe("reading");
  });

  it("waits for the panels to be drawn once the recording is open", () => {
    const at = { openedMs: 100, busy: 0, quietSinceMs: null };
    expect(openingPhase({ ...at, nowMs: 100 + SETTLE_MS - 1 })).toBe("reading");
    expect(openingPhase({ ...at, nowMs: 100 + SETTLE_MS })).toBe("done");
  });

  it("waits a moment after the last panel is done, in case another starts", () => {
    const at = { openedMs: 100, busy: 0, quietSinceMs: 2_000 };
    expect(openingPhase({ ...at, nowMs: 2_000 + SETTLE_MS - 1 })).toBe(
      "reading",
    );
    expect(openingPhase({ ...at, nowMs: 2_000 + SETTLE_MS })).toBe("done");
  });

  it("ignores a panel that went quiet before the recording was open", () => {
    expect(
      openingPhase({
        openedMs: 1_000,
        nowMs: 1_100,
        busy: 0,
        quietSinceMs: 10,
      }),
    ).toBe("reading");
  });

  it("lifts after the longest it may hold the page, even with a panel reading", () => {
    expect(
      openingPhase({
        openedMs: 100,
        nowMs: 100 + MOST_MS,
        busy: 2,
        quietSinceMs: null,
      }),
    ).toBe("done");
  });
});

describe("openingName", () => {
  it("names one file by its name", () => {
    expect(openingName(["/data/runs/oval.mcap"])).toBe("oval.mcap");
  });

  it("names a recording at a URL by its file, without the query", () => {
    expect(
      openingName(["https://example.com/r/Example%20013.mcap?token=abc"]),
    ).toBe("Example 013.mcap");
  });

  it("counts several files", () => {
    expect(openingName(["/a.mcap", "/b.mcap"])).toBe("2 recordings");
  });
});

describe("the ledger of panels reading", () => {
  afterEach(() => resetBusy());

  it("counts each panel once, and knows when the last one is done", () => {
    setBusy("plot:1", true, 10);
    setBusy("plot:1", true, 20);
    setBusy("map:2", true, 30);
    expect(busyNow()).toEqual({ busy: 2, quietSinceMs: null });
    setBusy("plot:1", false, 40);
    expect(busyNow()).toEqual({ busy: 1, quietSinceMs: null });
    setBusy("map:2", false, 50);
    expect(busyNow()).toEqual({ busy: 0, quietSinceMs: 50 });
  });

  it("tells a listener only of changes", () => {
    const heard = vi.fn();
    const stop = onBusy(heard);
    setBusy("plot:1", true);
    setBusy("plot:1", true);
    setBusy("plot:1", false);
    setBusy("plot:2", false);
    expect(heard).toHaveBeenCalledTimes(2);
    stop();
    setBusy("plot:1", true);
    expect(heard).toHaveBeenCalledTimes(2);
  });
});

describe("liftAfterMs", () => {
  it("should lift at once when the screen never showed", () => {
    expect(liftAfterMs(null, 5_000)).toBe(0);
  });

  it("should stay up for the least time when the recording opened just after it showed", () => {
    expect(liftAfterMs(1_000, 1_100)).toBe(LEAST_SHOWN_MS - 100);
  });

  it("should still let the colour fill the rest of the logo after a long wait", () => {
    expect(liftAfterMs(1_000, 60_000)).toBe(FILL_MS.done);
  });
});
