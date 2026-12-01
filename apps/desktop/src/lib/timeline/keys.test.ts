import { describe, expect, it } from "vitest";
import type { KeyPress } from "../workbench/signal-list-toggle";
import {
  isEventKey,
  isExportKey,
  isTimelineKey,
  rangeEndKey,
  rangeKey,
  zoomKey,
} from "./keys";

const press = (change: Partial<KeyPress>): KeyPress => ({
  key: "j",
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...change,
});

describe("isTimelineKey", () => {
  it("should be Command-J on a Mac and Control-J elsewhere", () => {
    expect(isTimelineKey(press({ metaKey: true }), true)).toBe(true);
    expect(isTimelineKey(press({ ctrlKey: true }), false)).toBe(true);
  });

  it("should leave J alone, and J with other keys, to others", () => {
    expect(isTimelineKey(press({}), true)).toBe(false);
    expect(isTimelineKey(press({ ctrlKey: true }), true)).toBe(false);
    expect(isTimelineKey(press({ metaKey: true, shiftKey: true }), true)).toBe(
      false,
    );
  });
});

describe("zoomKey", () => {
  it("should zoom in on = and +, out on - and _, and show everything on 0", () => {
    expect(
      ["=", "+", "-", "_", "0"].map((key) => zoomKey(press({ key }))),
    ).toEqual(["in", "in", "out", "out", "all"]);
  });

  it("should leave those keys with Command, Control or Option to others", () => {
    expect(zoomKey(press({ key: "=", metaKey: true }))).toBeNull();
    expect(zoomKey(press({ key: "0", ctrlKey: true }))).toBeNull();
  });
});

describe("rangeEndKey", () => {
  it("should set a range's start with I and its end with O", () => {
    expect(rangeEndKey(press({ key: "i" }))).toBe("from");
    expect(rangeEndKey(press({ key: "o" }))).toBe("to");
  });

  it("should leave I and O with another key held, and other keys, to others", () => {
    expect(rangeEndKey(press({ key: "i", metaKey: true }))).toBeNull();
    expect(rangeEndKey(press({ key: "O", shiftKey: true }))).toBeNull();
    expect(rangeEndKey(press({ key: "p" }))).toBeNull();
  });
});

describe("rangeKey", () => {
  it("should zoom on Z, copy on Command-C and let go on Escape", () => {
    expect(rangeKey(press({ key: "z" }), true)).toBe("zoom");
    expect(rangeKey(press({ key: "c", metaKey: true }), true)).toBe("copy");
    expect(rangeKey(press({ key: "c", ctrlKey: true }), false)).toBe("copy");
    expect(rangeKey(press({ key: "Escape" }), true)).toBe("clear");
  });

  it("should leave C alone, and Command-C off a Mac, to others", () => {
    expect(rangeKey(press({ key: "c" }), true)).toBeNull();
    expect(rangeKey(press({ key: "c", ctrlKey: true }), true)).toBeNull();
    expect(rangeKey(press({ key: "z", shiftKey: true }), true)).toBeNull();
  });
});

describe("isEventKey", () => {
  it("should be Command-E on a Mac and Control-E elsewhere, as Foxglove's", () => {
    expect(isEventKey(press({ key: "e", metaKey: true }), true)).toBe(true);
    expect(isEventKey(press({ key: "e", ctrlKey: true }), false)).toBe(true);
  });

  it("should leave E alone, and E with other keys, to others", () => {
    expect(isEventKey(press({ key: "e" }), true)).toBe(false);
    expect(isEventKey(press({ key: "e", ctrlKey: true }), true)).toBe(false);
    expect(
      isEventKey(press({ key: "e", metaKey: true, shiftKey: true }), true),
    ).toBe(false);
  });
});

describe("isExportKey", () => {
  it("should be Shift-Command-E on a Mac and Shift-Control-E elsewhere, whichever case E reads in", () => {
    expect(
      isExportKey(press({ key: "E", metaKey: true, shiftKey: true }), true),
    ).toBe(true);
    expect(
      isExportKey(press({ key: "e", ctrlKey: true, shiftKey: true }), false),
    ).toBe(true);
  });

  it("should leave Command-E to events and other keys to others", () => {
    expect(isExportKey(press({ key: "e", metaKey: true }), true)).toBe(false);
    expect(
      isExportKey(press({ key: "E", ctrlKey: true, shiftKey: true }), true),
    ).toBe(false);
    expect(
      isExportKey(
        press({ key: "E", metaKey: true, shiftKey: true, altKey: true }),
        true,
      ),
    ).toBe(false);
  });
});
