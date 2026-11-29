import { describe, expect, it } from "vitest";
import { MOST_SIGNALS } from "@/lib/dashboard/layout";
import { addPath, applySuggestion, keyAction, problemSpan } from "./path-input";

describe("applySuggestion", () => {
  it("should put a topic in place of what was typed of it", () => {
    expect(
      applySuggestion("/fix", [0, 4], { text: "/fixture/pose", detail: "" }),
    ).toEqual({ text: "/fixture/pose", cursor: 13 });
  });

  it("should put a field after the dot, keeping what follows", () => {
    expect(
      applySuggestion("/p.pose.po.z", [8, 10], {
        text: "position",
        detail: "",
      }),
    ).toEqual({ text: "/p.pose.position.z", cursor: 16 });
  });

  it("should keep a range past the end inside the text", () => {
    expect(applySuggestion("/a.", [9, 12], { text: "x", detail: "" })).toEqual({
      text: "/a.x",
      cursor: 4,
    });
  });
});

describe("keyAction", () => {
  it("should move round the suggestions at either end", () => {
    expect(keyAction("ArrowDown", true, 3, 2)).toEqual({ kind: "move", to: 0 });
    expect(keyAction("ArrowDown", true, 3, -1)).toEqual({
      kind: "move",
      to: 0,
    });
    expect(keyAction("ArrowUp", true, 3, 0)).toEqual({ kind: "move", to: 2 });
    expect(keyAction("ArrowUp", true, 3, -1)).toEqual({ kind: "move", to: 2 });
  });

  it("should take the highlighted suggestion with Tab, and with Enter only if one is highlighted", () => {
    expect(keyAction("Tab", true, 3, -1)).toEqual({ kind: "take" });
    expect(keyAction("Enter", true, 3, 1)).toEqual({ kind: "take" });
    expect(keyAction("Enter", true, 3, -1)).toEqual({ kind: "none" });
  });

  it("should put the suggestions away with Escape", () => {
    expect(keyAction("Escape", true, 3, 0)).toEqual({ kind: "close" });
  });

  it("should do nothing while no suggestion is shown", () => {
    expect(keyAction("ArrowDown", false, 3, 0)).toEqual({ kind: "none" });
    expect(keyAction("Tab", true, 0, -1)).toEqual({ kind: "none" });
    expect(keyAction("a", true, 3, 0)).toEqual({ kind: "none" });
  });
});

describe("addPath", () => {
  it("should add a path once, trimmed, up to what a plot shows", () => {
    expect(addPath(["/a.x"], " /a.y ")).toEqual(["/a.x", "/a.y"]);
    expect(addPath(["/a.x"], "/a.x")).toEqual(["/a.x"]);
    expect(addPath(["/a.x"], "  ")).toEqual(["/a.x"]);
    const full = Array.from({ length: MOST_SIGNALS }, (_, i) => `/t.v${i}`);
    expect(addPath(full, "/t.more")).toEqual(full);
  });
});

describe("problemSpan", () => {
  it("should split the text around the part that is wrong", () => {
    expect(problemSpan("/p.positon.x", { start: 2, end: 10 })).toEqual({
      before: "/p",
      at: ".positon",
      after: ".x",
    });
  });

  it("should give nothing for no problem or an empty part", () => {
    expect(problemSpan("/p", null)).toBeNull();
    expect(problemSpan("/p", { start: 5, end: 9 })).toBeNull();
  });
});
