import { describe, expect, it } from "vitest";
import { SERIES_COLORS } from "../workbench/palette";
import {
  editable,
  eventAt,
  eventColors,
  eventLabel,
  fixedBecause,
  gripAt,
  inOrder,
  NO_TYPE,
  propertiesOf,
  rangeOfEvent,
  readEvent,
  rowsOf,
  sameProperties,
  stretchForNew,
  type TimelineEvent,
} from "./events";

const MS = 1_000_000n;
const T0 = 1_763_400_000_000_000_000n;

const event = (
  startMs: number,
  endMs: number,
  metadata: Record<string, string> = {},
  from: TimelineEvent["from"] = "kept",
): TimelineEvent => ({
  id: `kept:${startMs}`,
  startNs: T0 + BigInt(startMs) * MS,
  endNs: T0 + BigInt(endMs) * MS,
  metadata,
  from,
  slot: null,
});

describe("readEvent", () => {
  it("reads its times to the nanosecond, past what a double holds", () => {
    expect(
      readEvent({
        id: "recording:0",
        start_ns: "1763400000000000001",
        end_ns: "1763400000000000002",
        metadata: { name: "lift" },
        from: "recording",
      }),
    ).toEqual({
      id: "recording:0",
      startNs: 1_763_400_000_000_000_001n,
      endNs: 1_763_400_000_000_000_002n,
      metadata: { name: "lift" },
      from: "recording",
      slot: null,
    });
    expect(
      readEvent({
        id: "B/recording:0",
        start_ns: "1",
        end_ns: "2",
        metadata: {},
        from: "recording",
        slot: "B",
      }).slot,
    ).toBe("B");
  });
});

describe("eventLabel", () => {
  it("is its name, or its type, or its first property, or Event", () => {
    expect(eventLabel(event(0, 1, { surface: "tile", type: " skid " }))).toBe(
      "skid",
    );
    expect(eventLabel(event(0, 1, { name: " slip ", type: "fault" }))).toBe(
      "slip",
    );
    expect(eventLabel(event(0, 1, { arm: "left" }))).toBe("arm: left");
    expect(eventLabel(event(0, 1, { name: "" }))).toBe("Event");
  });
});

describe("eventColors", () => {
  it("gives each type the palette's colours in the order they first appear, and none grey", () => {
    const events = [
      event(0, 1, { type: "fault" }),
      event(2, 3),
      event(4, 5, { type: "grasp" }),
      event(6, 7, { type: "fault" }),
    ];
    const color = eventColors(events);
    expect(events.map(color)).toEqual([
      SERIES_COLORS[0],
      NO_TYPE,
      SERIES_COLORS[1],
      SERIES_COLORS[0],
    ]);
  });

  it("gives a defined type its own colour, and the rest the palette's in order", () => {
    const events = [
      event(0, 1, { type: "fault" }),
      event(2, 3, { type: "grasp" }),
    ];
    const color = eventColors(events, [
      { name: "grasp", color: 5, properties: [] },
    ]);
    expect(events.map(color)).toEqual([SERIES_COLORS[0], SERIES_COLORS[5]]);
  });
});

describe("eventAt", () => {
  const view = { startMs: 0, spanMs: 1000 };

  it("finds the event under the pointer, the shortest where they overlap", () => {
    const long = event(100, 900);
    const short = event(400, 450);
    expect(eventAt([long, short], T0, view, 1000, 420)).toBe(short);
    expect(eventAt([long, short], T0, view, 1000, 200)).toBe(long);
    expect(eventAt([long, short], T0, view, 1000, 950)).toBeNull();
  });

  it("reaches a few pixels either side of a moment", () => {
    const moment = event(500, 500);
    expect(eventAt([moment], T0, view, 1000, 503)).toBe(moment);
    expect(eventAt([moment], T0, view, 1000, 506)).toBeNull();
  });
});

describe("a new event and a selected one", () => {
  it("covers the range when there is one, else is a moment at the playhead", () => {
    const range = { fromNs: T0, toNs: T0 + 5n * MS };
    expect(stretchForNew(range, T0 + 9n)).toEqual({
      startNs: T0,
      endNs: T0 + 5n * MS,
    });
    expect(stretchForNew(null, T0 + 9n)).toEqual({
      startNs: T0 + 9n,
      endNs: T0 + 9n,
    });
  });

  it("makes its stretch the range, and a moment none", () => {
    expect(rangeOfEvent(event(10, 20))).toEqual({
      fromNs: T0 + 10n * MS,
      toNs: T0 + 20n * MS,
    });
    expect(rangeOfEvent(event(10, 10))).toBeNull();
  });
});

describe("editing properties", () => {
  it("shows name first, then the rest by name, and a name to type when there are none", () => {
    expect(rowsOf({ type: "fault", arm: "left", name: "slip" })).toEqual([
      { key: "name", value: "slip" },
      { key: "arm", value: "left" },
      { key: "type", value: "fault" },
    ]);
    expect(rowsOf({})).toEqual([{ key: "name", value: "" }]);
  });

  it("keeps rows with a name, leaves out those with no value, and refuses a value without a name or a name twice", () => {
    expect(
      propertiesOf([
        { key: " name ", value: "slip" },
        { key: "", value: " " },
        { key: "note", value: "" },
      ]),
    ).toEqual({ metadata: { name: "slip" } });
    expect(propertiesOf([{ key: "", value: "left" }])).toEqual({
      problem: '"left" needs a name',
    });
    expect(
      propertiesOf([
        { key: "a", value: "1" },
        { key: "a ", value: "2" },
      ]),
    ).toEqual({ problem: "a is given twice" });
  });

  it("tells properties that say the same from ones that do not", () => {
    expect(sameProperties({ a: "1", b: "2" }, { b: "2", a: "1" })).toBe(true);
    expect(sameProperties({ a: "1" }, { a: "1", b: "" })).toBe(false);
    expect(sameProperties({ a: "1" }, { a: "2" })).toBe(false);
  });

  it("says why an event from elsewhere cannot be changed here", () => {
    expect(fixedBecause(event(0, 1, {}, "kept"))).toBeNull();
    expect(fixedBecause(event(0, 1, {}, "recording"))).toContain(
      "not written to",
    );
    expect(
      fixedBecause(event(0, 1, { machine: "bench:8080" }, "episode")),
    ).toContain("bench:8080");
    expect(fixedBecause({ ...event(0, 1), slot: "B" })).toContain("slot B");
  });
});

describe("inOrder", () => {
  it("puts events by when they start, then by when they end, past what a double holds", () => {
    const late = { ...event(0, 1), id: "a", startNs: T0 + 2n, endNs: T0 + 2n };
    const long = { ...event(0, 1), id: "b", startNs: T0 + 1n, endNs: T0 + 9n };
    const short = { ...event(0, 1), id: "c", startNs: T0 + 1n, endNs: T0 + 3n };
    expect(inOrder([late, long, short]).map((e) => e.id)).toEqual([
      "c",
      "b",
      "a",
    ]);
  });
});

describe("gripAt", () => {
  // 1,000 ms across 1,000 px: a pixel a millisecond.
  const view = { startMs: 0, spanMs: 1000 };
  const stretch = event(200, 600);

  it("takes hold of the end pressed near, else the whole event", () => {
    expect(gripAt(stretch, T0, view, 1000, 203)).toBe("start");
    expect(gripAt(stretch, T0, view, 1000, 596)).toBe("end");
    expect(gripAt(stretch, T0, view, 1000, 400)).toBe("move");
  });

  it("takes hold of a moment by the side pressed, so it can be dragged out", () => {
    const moment = event(500, 500);
    expect(gripAt(moment, T0, view, 1000, 503)).toBe("end");
    expect(gripAt(moment, T0, view, 1000, 497)).toBe("start");
    expect(gripAt(moment, T0, view, 1000, 500)).toBe("move");
  });

  it("keeps the middle of a narrow event to move it by", () => {
    const narrow = event(500, 509);
    expect(gripAt(narrow, T0, view, 1000, 501)).toBe("start");
    expect(gripAt(narrow, T0, view, 1000, 504)).toBe("move");
    expect(gripAt(narrow, T0, view, 1000, 508)).toBe("end");
  });
});

describe("editable", () => {
  it("is true only of an event made here, of the recording open alone", () => {
    expect(editable({ ...event(0, 1), from: "kept" })).toBe(true);
    expect(editable({ ...event(0, 1), from: "kept", slot: "B" })).toBe(false);
    expect(editable({ ...event(0, 1), from: "recording" })).toBe(false);
  });
});
