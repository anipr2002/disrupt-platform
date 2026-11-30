import { describe, expect, it } from "vitest";
import type { KeyPress } from "../workbench/signal-list-toggle";
import { isTimelineKey, zoomKey } from "./keys";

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
