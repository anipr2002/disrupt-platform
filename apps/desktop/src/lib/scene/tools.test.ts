import { describe, expect, it } from "vitest";
import { NOTHING_PICKED, picked, sceneKey } from "./tools";

const key = (k: string, more: Partial<KeyboardEvent> = {}) => ({
  key: k,
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  ...more,
});

describe("sceneKey", () => {
  it("should pick each tool by its letter", () => {
    expect(sceneKey(key("v"), true)).toEqual({ kind: "tool", tool: "select" });
    expect(sceneKey(key("M"), true)).toEqual({ kind: "tool", tool: "measure" });
    expect(sceneKey(key("t"), true)).toEqual({
      kind: "tool",
      tool: "translate",
    });
    expect(sceneKey(key("r"), true)).toEqual({ kind: "tool", tool: "rotate" });
  });

  it("should give the view's own keys", () => {
    expect(sceneKey(key("f"), true)).toEqual({ kind: "fit" });
    expect(sceneKey(key("a"), true)).toEqual({ kind: "axes" });
    expect(sceneKey(key("g"), true)).toEqual({ kind: "grid" });
    expect(sceneKey(key("l"), true)).toEqual({ kind: "readout" });
    expect(sceneKey(key("s"), true)).toEqual({ kind: "snap" });
    expect(sceneKey(key("7"), true)).toEqual({ kind: "look", along: "top" });
    expect(sceneKey(key("Escape"), true)).toEqual({ kind: "escape" });
  });

  it("should move the selected arm with E, and plan or run with Enter", () => {
    expect(sceneKey(key("e"), true)).toEqual({ kind: "move" });
    expect(sceneKey(key("E"), false)).toEqual({ kind: "move" });
    expect(sceneKey(key("Enter"), true)).toEqual({ kind: "enter" });
    // Held with another key, they are someone else's.
    expect(sceneKey(key("Enter", { shiftKey: true }), true)).toBeNull();
    expect(sceneKey(key("Enter", { metaKey: true }), true)).toBeNull();
    expect(sceneKey(key("e", { ctrlKey: true }), false)).toBeNull();
  });

  it("should show or hide the tree with Command-B on a Mac and Control-B elsewhere", () => {
    expect(sceneKey(key("b", { metaKey: true }), true)).toEqual({
      kind: "tree",
    });
    expect(sceneKey(key("b", { ctrlKey: true }), false)).toEqual({
      kind: "tree",
    });
    expect(sceneKey(key("b", { ctrlKey: true }), true)).toBeNull();
  });

  it("should leave letters held with a modifier, or Shift, to others", () => {
    expect(sceneKey(key("v", { metaKey: true }), true)).toBeNull();
    expect(sceneKey(key("m", { shiftKey: true }), true)).toBeNull();
    expect(sceneKey(key("q"), true)).toBeNull();
  });
});

describe("sceneKey in build mode", () => {
  it("should turn build mode on and off with B and add an obstacle with O", () => {
    expect(sceneKey(key("b"), true)).toEqual({ kind: "build" });
    expect(sceneKey(key("O"), true)).toEqual({ kind: "obstacle" });
  });

  it("should take out what is selected with Delete or Backspace", () => {
    expect(sceneKey(key("Delete"), true)).toEqual({ kind: "delete" });
    expect(sceneKey(key("Backspace"), false)).toEqual({ kind: "delete" });
  });

  it("should save with Command-S on a Mac and Control-S elsewhere", () => {
    expect(sceneKey(key("s", { metaKey: true }), true)).toEqual({
      kind: "save",
    });
    expect(sceneKey(key("s", { ctrlKey: true }), false)).toEqual({
      kind: "save",
    });
    expect(sceneKey(key("s", { ctrlKey: true }), true)).toBeNull();
    expect(
      sceneKey(key("s", { metaKey: true, shiftKey: true }), true),
    ).toBeNull();
  });
});

describe("picked", () => {
  it("should select what is clicked and let go of it on empty space", () => {
    const one = picked(NOTHING_PICKED, "f:table", "select", false);
    expect(one).toEqual({ selected: "f:table", measured: [] });
    expect(picked(one, null, "select", false)).toEqual(NOTHING_PICKED);
  });

  it("should measure from what is selected to what is Shift-clicked", () => {
    const one = picked(NOTHING_PICKED, "f:table", "select", false);
    expect(picked(one, "f:ball", "select", true)).toEqual({
      selected: "f:table",
      measured: ["f:table", "f:ball"],
    });
  });

  it("should select with Shift when nothing is selected", () => {
    expect(picked(NOTHING_PICKED, "f:ball", "select", true)).toEqual({
      selected: "f:ball",
      measured: [],
    });
  });

  it("should measure first then second with the measure tool, and start again on a third", () => {
    const first = picked(NOTHING_PICKED, "f:table", "measure", false);
    expect(first.measured).toEqual(["f:table"]);
    const second = picked(first, "f:ball", "measure", false);
    expect(second).toEqual({
      selected: "f:ball",
      measured: ["f:table", "f:ball"],
    });
    expect(picked(second, "f:cam1", "measure", false).measured).toEqual([
      "f:cam1",
    ]);
  });

  it("should not measure from a thing to itself, nor drop a measurement on empty space", () => {
    const first = picked(NOTHING_PICKED, "f:table", "measure", false);
    expect(picked(first, "f:table", "measure", false).measured).toEqual([
      "f:table",
    ]);
    expect(picked(first, null, "measure", false)).toBe(first);
  });

  it("should let go of a measurement on a plain click", () => {
    const measuring = { selected: "f:ball", measured: ["f:table", "f:ball"] };
    expect(picked(measuring, "f:cam1", "select", false)).toEqual({
      selected: "f:cam1",
      measured: [],
    });
  });
});
