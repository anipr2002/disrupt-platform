import { describe, expect, it } from "vitest";
import {
  costText,
  deleted,
  isScriptSaveKey,
  logText,
  newScript,
  offsetOf,
  placeOf,
  renamed,
  shownScript,
  skeleton,
} from "./scripts";

const press = (key: string, mods: Partial<Record<string, boolean>> = {}) => ({
  key,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

describe("the User Scripts panel's rules", () => {
  it("makes a new script whose output no other script writes", () => {
    const first = newScript({}, () => "a");
    const second = newScript({ a: first.script }, () => "b");

    expect(first).toMatchObject({ id: "a", script: { name: "Untitled" } });
    expect(first.script.sourceCode).toContain(
      'export const output = "/studio_script/output_topic";',
    );
    expect(second.script.name).toBe("Untitled 2");
    expect(second.script.sourceCode).toContain(
      'export const output = "/studio_script/output_topic_2";',
    );
  });

  it("renames a script, leaving it alone for a blank name", () => {
    const scripts = { a: { name: "Old", sourceCode: "x" } };

    expect(renamed(scripts, "a", "  Doubled ")).toEqual({
      a: { name: "Doubled", sourceCode: "x" },
    });
    expect(renamed(scripts, "a", "   ")).toBe(scripts);
  });

  it("deletes a script and shows the next one, else the last", () => {
    const one = { name: "1", sourceCode: "" };
    const scripts = { a: one, b: one, c: one };

    expect(deleted(scripts, "b").selected).toBe("c");
    expect(deleted(scripts, "c").selected).toBe("b");
    expect(Object.keys(deleted(scripts, "a").scripts)).toEqual(["b", "c"]);
    expect(deleted({ a: one }, "a")).toEqual({
      scripts: {},
      selected: undefined,
    });
  });

  it("shows the script chosen while it is there, else the first", () => {
    const one = { name: "1", sourceCode: "" };

    expect(shownScript({ a: one, b: one }, "b")).toBe("b");
    expect(shownScript({ a: one, b: one }, "gone")).toBe("a");
    expect(shownScript({}, undefined)).toBeUndefined();
  });

  it("saves on ⌘S on a Mac and Ctrl+S elsewhere, and on nothing else", () => {
    expect(isScriptSaveKey(press("s", { metaKey: true }), true)).toBe(true);
    expect(isScriptSaveKey(press("s", { ctrlKey: true }), false)).toBe(true);
    expect(isScriptSaveKey(press("s", { ctrlKey: true }), true)).toBe(false);
    expect(
      isScriptSaveKey(press("s", { metaKey: true, shiftKey: true }), true),
    ).toBe(false);
  });

  it("finds a 1-based line and column in the code, kept within its line", () => {
    const text = "ab\ncdef\ng";

    expect(offsetOf(text, 2, 3)).toBe(5);
    expect(offsetOf(text, 2, 99)).toBe(7);
    expect(offsetOf(text, 9, 1)).toBe(text.length);
  });

  it("says where a problem is, and what was logged, as the lists show them", () => {
    expect(
      placeOf({
        severity: 8,
        message: "",
        source: "Typescript",
        line: 4,
        column: 7,
      }),
    ).toBe("4:7");
    expect(placeOf({ severity: 8, message: "", source: "Runtime" })).toBeNull();
    expect(logText("hi")).toBe("hi");
    expect(logText({ a: [1] })).toBe('{"a":[1]}');
  });

  it("says what a script costs a message in a unit that shows its figures", () => {
    expect(costText(0.00064)).toBe("0.6 µs/message");
    expect(costText(0.25)).toBe("0.25 ms/message");
  });

  it("starts a script from a skeleton that compiles as Foxglove's does", () => {
    expect(skeleton("/out")).toContain(
      'export const inputs = ["/input/topic"];',
    );
  });
});
