/**
 * The check every panel's own tests run on its definition (`registry.ts`, "Adding a
 * panel"). For tests only: it is never imported by the app.
 */

import { expect } from "vitest";
import type { AnyPanel } from "./registry";
import { fieldsOf, treeProblems } from "./settings";

/**
 * What every panel's definition must hold, as each panel's own tests check it: a type
 * Foxglove would write, words for the menu, sources, a settings tree with nothing
 * wrong in it, and defaults that tree can read.
 */
export function checkDefinition(definition: AnyPanel) {
  expect(definition.type.trim()).not.toBe("");
  expect(definition.type).not.toBe("Tab");
  expect(definition.title.trim()).not.toBe("");
  expect(definition.words.trim()).not.toBe("");
  expect(definition.sources.length).toBeGreaterThan(0);
  const tree = definition.settings(definition.defaultConfig);
  expect(treeProblems(tree)).toEqual([]);
  // Every field the defaults show reads a value of the kind it keeps, or none. Foxglove
  // writes an empty number as "" (Plot's `minYValue`), which the field shows as empty.
  for (const placed of fieldsOf(tree, definition.defaultConfig)) {
    if (placed.value === undefined) continue;
    const kind = placed.field.input;
    if (kind === "number" && placed.value !== "")
      expect(typeof placed.value).toBe("number");
    if (kind === "toggle") expect(typeof placed.value).toBe("boolean");
    if (kind === "text" || kind === "topic" || kind === "path")
      expect(typeof placed.value).toBe("string");
  }
  expect(typeof definition.load).toBe("function");
}
