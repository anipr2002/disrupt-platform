import { describe, expect, it } from "vitest";
import {
  dragged,
  parseElapsed,
  snapped,
  snappedStretch,
  stretchWords,
  toMillisecond,
  typedTime,
} from "./event-times";

const S = 1_000_000_000n;
const MS = 1_000_000n;
const ORIGIN = 1_700_000_000n * S;
const LAST = ORIGIN + 20n * S;
const EVENT = { startNs: ORIGIN + 4n * S, endNs: ORIGIN + 6n * S + 500n * MS };

describe("parseElapsed", () => {
  it("should read each shape the playback bar writes, to the nanosecond", () => {
    expect(parseElapsed("12.345")).toBe(12n * S + 345n * MS);
    expect(parseElapsed("12.345 s")).toBe(12n * S + 345n * MS);
    expect(parseElapsed("4:12.345")).toBe(252n * S + 345n * MS);
    expect(parseElapsed("1:23:45.678")).toBe(5025n * S + 678n * MS);
    expect(parseElapsed(" 7 ")).toBe(7n * S);
    expect(parseElapsed("0.000000001")).toBe(1n);
  });

  it("should read nothing that is not a time", () => {
    for (const text of [
      "",
      "soon",
      "-1",
      "1.2.3",
      "4:72.000",
      "1:60:00",
      "1.0000000001",
    ])
      expect(parseElapsed(text)).toBeNull();
  });
});

describe("stretchWords", () => {
  it("should write the start and end into the recording, and the length in seconds", () => {
    expect(stretchWords(EVENT, ORIGIN, "s")).toEqual({
      start: "4.000",
      end: "6.500",
      duration: "2.500",
    });
    expect(stretchWords(EVENT, ORIGIN, "m").start).toBe("0:04.000");
  });
});

describe("typedTime", () => {
  it("should move the whole event when its start is typed, keeping its length", () => {
    expect(typedTime(EVENT, "start", "10.000", ORIGIN, LAST)).toEqual({
      startNs: ORIGIN + 10n * S,
      endNs: ORIGIN + 12n * S + 500n * MS,
    });
  });

  it("should move only the end when the end or the length is typed", () => {
    expect(typedTime(EVENT, "end", "8.250", ORIGIN, LAST)).toEqual({
      startNs: EVENT.startNs,
      endNs: ORIGIN + 8n * S + 250n * MS,
    });
    expect(typedTime(EVENT, "duration", "0", ORIGIN, LAST)).toEqual({
      startNs: EVENT.startNs,
      endNs: EVENT.startNs,
    });
  });

  it("should refuse an end before the start, a time past the recording, or words", () => {
    expect(typedTime(EVENT, "end", "3.000", ORIGIN, LAST)).toEqual({
      problem: "An event cannot end before it starts",
    });
    expect(typedTime(EVENT, "start", "19.000", ORIGIN, LAST)).toEqual({
      problem: "An event stays within the recording",
    });
    expect(typedTime(EVENT, "duration", "long", ORIGIN, LAST)).toHaveProperty(
      "problem",
      "A length is seconds, such as 2.500",
    );
  });
});

describe("dragged", () => {
  it("should move one end, stopping at the other", () => {
    expect(dragged(EVENT, "start", S, ORIGIN, LAST).startNs).toBe(
      ORIGIN + 5n * S,
    );
    expect(dragged(EVENT, "start", 10n * S, ORIGIN, LAST)).toEqual({
      startNs: EVENT.endNs,
      endNs: EVENT.endNs,
    });
    expect(dragged(EVENT, "end", -10n * S, ORIGIN, LAST)).toEqual({
      startNs: EVENT.startNs,
      endNs: EVENT.startNs,
    });
  });

  it("should move the whole event within the recording, keeping its length", () => {
    expect(dragged(EVENT, "move", -10n * S, ORIGIN, LAST)).toEqual({
      startNs: ORIGIN,
      endNs: ORIGIN + 2n * S + 500n * MS,
    });
    expect(dragged(EVENT, "move", 30n * S, ORIGIN, LAST)).toEqual({
      startNs: LAST - 2n * S - 500n * MS,
      endNs: LAST,
    });
  });
});

describe("snapping", () => {
  it("should take the nearest target within reach, and none beyond it", () => {
    expect(snapped(100n, [90n, 104n], 5n)).toBe(104n);
    expect(snapped(100n, [80n, 120n], 5n)).toBe(100n);
  });

  it("should snap a moved event by whichever end lands nearer, keeping its length", () => {
    const moved = snappedStretch(
      { startNs: 1000n, endNs: 1500n },
      "move",
      [1003n, 1498n],
      10n,
    );
    expect(moved).toEqual({ startNs: 998n, endNs: 1498n });
  });

  it("should snap the end held, not past the other end", () => {
    expect(
      snappedStretch({ startNs: 1000n, endNs: 1500n }, "end", [995n], 600n),
    ).toEqual({ startNs: 1000n, endNs: 1000n });
  });
});

describe("toMillisecond", () => {
  it("should round to the whole millisecond from the origin", () => {
    expect(toMillisecond(ORIGIN + 1_499_999n, ORIGIN)).toBe(ORIGIN + MS);
    expect(toMillisecond(ORIGIN + 1_500_000n, ORIGIN)).toBe(ORIGIN + 2n * MS);
  });
});
