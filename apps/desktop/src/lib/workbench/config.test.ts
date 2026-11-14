import { describe, expect, it } from "vitest";
import { configProblem, isSaveKey } from "./config";

describe("configProblem", () => {
  it("lets a JSON object be saved", () => {
    expect(configProblem('{ "components": [] }')).toBeNull();
  });

  it("says text is not JSON, with the parser's reason", () => {
    expect(configProblem('{ "components": [ }')).toMatch(/^Not JSON: .+/);
  });

  it("does not say JSON twice", () => {
    expect(configProblem("{")).not.toMatch(/^Not JSON: JSON/i);
  });

  it.each(["[]", "null", "12", '"text"'])("refuses %s", (text) => {
    expect(configProblem(text)).toBe(
      "A configuration is a JSON object, in { }",
    );
  });
});

describe("isSaveKey", () => {
  const press = (change: Partial<Parameters<typeof isSaveKey>[0]>) => ({
    key: "s",
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    ...change,
  });

  it("is ⌘S on a Mac and Ctrl+S elsewhere", () => {
    expect([
      isSaveKey(press({ metaKey: true }), true),
      isSaveKey(press({ ctrlKey: true }), false),
    ]).toEqual([true, true]);
  });

  it("is not the other platform's shortcut, or a plain s", () => {
    expect([
      isSaveKey(press({ ctrlKey: true }), true),
      isSaveKey(press({ metaKey: true }), false),
      isSaveKey(press({}), true),
      isSaveKey(press({ metaKey: true, shiftKey: true }), true),
    ]).toEqual([false, false, false, false]);
  });
});
