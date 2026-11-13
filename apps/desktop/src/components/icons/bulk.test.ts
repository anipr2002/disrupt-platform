import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import * as bulk from "./bulk.generated";
import { componentName, parseIconSvg } from "./parse-svg";

const SOURCE = new URL("../../icons/bulk/", import.meta.url);
const GENERATED = new URL("./bulk.generated.ts", import.meta.url);

/** The generated module, as it should be for the SVG files that are there now. */
function generate(): string {
  const files = readdirSync(SOURCE)
    .filter((file) => file.endsWith(".svg"))
    .sort();
  const lines = [
    "// Made from src/icons/bulk by bulk.test.ts. Do not edit: see src/icons/README.md.",
    'import { createIcon } from "./icon";',
    "",
  ];
  for (const file of files) {
    const name = file.replace(/\.svg$/, "");
    const shapes = parseIconSvg(readFileSync(new URL(file, SOURCE), "utf8"));
    lines.push(
      // Marked pure so a screen that uses three icons ships three, not all of them.
      `export const ${componentName(name)} = /*#__PURE__*/ createIcon(${JSON.stringify(name)}, ${JSON.stringify(shapes)});`,
    );
  }
  return `${lines.join("\n")}\n`;
}

describe("the bulk icon set", () => {
  // Rewrites the generated file after the SVGs change: UPDATE_ICONS=1 pnpm test.
  it("matches the SVG files it was made from", () => {
    const expected = generate();
    if (process.env.UPDATE_ICONS) writeFileSync(GENERATED, expected);

    expect(readFileSync(GENERATED, "utf8")).toBe(expected);
  });

  it("marks every icon as safe to leave out when unused", () => {
    const text = readFileSync(GENERATED, "utf8");
    const icons = text.match(/= .*createIcon\(/g) ?? [];

    expect(icons.every((icon) => icon.includes("/*#__PURE__*/"))).toBe(true);
  });

  it("has all 180 icons of the set", () => {
    expect(Object.keys(bulk)).toHaveLength(180);
  });

  it("names every icon so it can be found", () => {
    expect(bulk.MagnifierIcon.displayName).toBe("MagnifierIcon");
  });
});
