import { describe, expect, it } from "vitest";
import {
  isToggleListKey,
  parseListShown,
  serializeListShown,
} from "./signal-list-toggle";

const key = (
  overrides: Partial<{
    key: string;
    metaKey: boolean;
    ctrlKey: boolean;
    altKey: boolean;
    shiftKey: boolean;
  }> = {},
) => ({
  key: "b",
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...overrides,
});

describe("isToggleListKey", () => {
  it("accepts Command-B on a Mac", () => {
    expect(isToggleListKey(key({ metaKey: true }), true)).toBe(true);
  });

  it("accepts Control-B elsewhere", () => {
    expect(isToggleListKey(key({ ctrlKey: true }), false)).toBe(true);
  });

  it("leaves Control-B alone on a Mac, where text fields use it to move back a character", () => {
    expect(isToggleListKey(key({ ctrlKey: true }), true)).toBe(false);
  });

  it("ignores Command-B outside a Mac", () => {
    expect(isToggleListKey(key({ metaKey: true }), false)).toBe(false);
  });

  it("accepts a capital B, as typed with Caps Lock on", () => {
    expect(isToggleListKey(key({ key: "B", metaKey: true }), true)).toBe(true);
  });

  it("ignores B on its own", () => {
    expect(isToggleListKey(key(), true)).toBe(false);
  });

  it("ignores another letter", () => {
    expect(isToggleListKey(key({ key: "n", metaKey: true }), true)).toBe(false);
  });

  it.each([
    ["Shift", { shiftKey: true }],
    ["Option", { altKey: true }],
    ["Control", { ctrlKey: true }],
  ])("ignores Command-B with %s also held", (_, extra) => {
    expect(isToggleListKey(key({ metaKey: true, ...extra }), true)).toBe(false);
  });
});

describe("the saved choice", () => {
  it("shows the list when nothing was saved", () => {
    expect(parseListShown(null)).toBe(true);
  });

  it("shows the list when what was saved is not understood", () => {
    expect(parseListShown("sideways")).toBe(true);
  });

  it.each([true, false])("reads back %s as it was saved", (shown) => {
    expect(parseListShown(serializeListShown(shown))).toBe(shown);
  });
});
