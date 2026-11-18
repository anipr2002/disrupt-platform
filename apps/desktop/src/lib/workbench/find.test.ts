import { describe, expect, it } from "vitest";
import type { Alert, Found, Wanted } from "@/lib/datalink/client";
import {
  alertsKey,
  alertText,
  extremeWord,
  findSignals,
  foundSummary,
  parseValue,
  stretchCount,
  trippedText,
  unreadText,
  wantedText,
} from "./find";

const WANTED: Wanted = { signal: "motor1/current", side: "above", value: 2 };

function found(
  stretchesIn: number[],
  rest: Partial<Omit<Found, "recordings">> & { more?: number } = {},
): Found {
  return {
    recordings: stretchesIn.map((count, i) => ({
      file: `auto/${i}.mcap`,
      unit: "A",
      stretches: Array.from({ length: count }, (_, n) => ({
        t0Ns: BigInt(n * 10),
        t1Ns: BigInt(n * 10 + 5),
        extreme: 3,
      })),
      more: rest.more ?? 0,
    })),
    searched: rest.searched ?? stretchesIn.length,
    writing: rest.writing ?? 0,
    unread: rest.unread ?? 0,
  };
}

describe("parseValue", () => {
  it.each([
    ["2", 2],
    [" 2.5 ", 2.5],
    ["-0.3", -0.3],
    [".5", 0.5],
    ["1e3", 1000],
    ["+4", 4],
  ])("reads %j as a number", (text, value) => {
    expect(parseValue(text)).toBe(value);
  });

  it.each([
    "",
    "  ",
    "two",
    "2 A",
    "0x10",
    "1e999",
    "Infinity",
    "2,5",
  ])("reads %j as no number", (text) => {
    expect(parseValue(text)).toBeNull();
  });
});

describe("wantedText", () => {
  it("says the side, the value and the unit", () => {
    expect(wantedText(WANTED, "A")).toBe("above 2 A");
  });

  it("leaves out a unit the signal does not have", () => {
    expect(wantedText({ ...WANTED, side: "below", value: -0.5 }, "")).toBe(
      "below -0.5",
    );
  });
});

describe("stretchCount", () => {
  it("counts the stretches past each recording's limit too", () => {
    expect(stretchCount(found([2, 1], { more: 4 }))).toBe(11);
  });
});

describe("foundSummary", () => {
  it("says how many stretches, in how many recordings, of how many searched", () => {
    expect(foundSummary(WANTED, "A", found([2, 1], { searched: 5 }))).toBe(
      "3 stretches in 2 recordings, of 5 searched.",
    );
  });

  it("says one stretch in one recording in the singular", () => {
    expect(foundSummary(WANTED, "A", found([1]))).toBe(
      "1 stretch in 1 recording, of 1 searched.",
    );
  });

  it("says the signal never went there when nothing was found", () => {
    expect(foundSummary(WANTED, "A", found([], { searched: 3 }))).toBe(
      "Never above 2 A in the 3 recordings searched.",
    );
  });

  it("says no recording holds the signal when none was searched", () => {
    expect(foundSummary(WANTED, "A", found([], { searched: 0 }))).toBe(
      "No finished recording holds motor1/current.",
    );
  });
});

describe("unreadText", () => {
  it("says nothing when every recording was searched", () => {
    expect(unreadText(found([1]))).toBeNull();
  });

  it("says the recording being made is searched once it ends", () => {
    expect(unreadText(found([1], { writing: 1 }))).toBe(
      "The recording being made now is searched once it ends.",
    );
  });

  it("says how many recordings could not be read", () => {
    expect(unreadText(found([1], { unread: 2 }))).toBe(
      "2 recordings could not be read.",
    );
  });

  it("says both when both happened", () => {
    expect(unreadText(found([1], { writing: 1, unread: 1 }))).toBe(
      "The recording being made now is searched once it ends. 1 recording could not be read.",
    );
  });
});

describe("extremeWord", () => {
  it("calls the furthest sample above a peak, and below the lowest", () => {
    expect([extremeWord("above"), extremeWord("below")]).toEqual([
      "peak",
      "lowest",
    ]);
  });
});

const ALERT: Alert = { ...WANTED, alert: 3, sinceNs: null };

describe("findSignals", () => {
  it("lists a signal the recordings and the machine both have once, by name", () => {
    const signals = findSignals(
      [
        { name: "motor1/current", unit: "A" },
        { name: "arm1/joint0", unit: "deg" },
      ],
      [
        { name: "motor1/current", unit: "mA" },
        { name: "battery", unit: "V" },
      ],
    );

    expect(signals).toEqual([
      { name: "arm1/joint0", unit: "deg" },
      { name: "battery", unit: "V" },
      { name: "motor1/current", unit: "mA" },
    ]);
  });
});

describe("alertText", () => {
  it("says the signal, the side, the value and the unit", () => {
    expect(alertText(ALERT, "A")).toBe("motor1/current above 2 A");
  });
});

describe("trippedText", () => {
  it("says nothing while the signal is not past the value", () => {
    expect(trippedText(ALERT)).toBeNull();
  });

  it("says since when it has been, to the second", () => {
    const since = BigInt(Date.UTC(2026, 10, 17, 14, 5, 11)) * 1_000_000n;

    expect(trippedText({ ...ALERT, sinceNs: since }, "UTC")).toBe(
      "Past it since 14:05:11",
    );
  });
});

describe("alertsKey", () => {
  it("changes when an alert trips", () => {
    expect(alertsKey([ALERT])).not.toBe(alertsKey([{ ...ALERT, sinceNs: 5n }]));
  });

  it("is the same for the same alerts read again", () => {
    expect(alertsKey([{ ...ALERT }])).toBe(alertsKey([ALERT]));
  });
});
