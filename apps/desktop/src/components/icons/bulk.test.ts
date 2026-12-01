import {
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { describe, expect, it } from "vitest";
import * as bulk from "./bulk.generated";
import { componentName, parseIconSvg } from "./parse-svg";

const SOURCE = new URL("../../icons/bulk/", import.meta.url);
const GENERATED = new URL("./bulk.generated.ts", import.meta.url);
/** One module per icon, which `bulk.generated.ts` names them all from. */
const ICONS = new URL("./bulk/", import.meta.url);

const HEADER =
  "// Made from src/icons/bulk by bulk.test.ts. Do not edit: see src/icons/README.md.";

/**
 * The generated modules, as they should be for the SVG files that are there now: one
 * per icon, by file name, and the one that names them all.
 *
 * One module per icon, so each page's scripts hold the icons it uses and no others. In
 * one module of 180 the bundler kept every icon used anywhere in the app in the one
 * script every page loads: the main screen shipped 55 icons where it shows 28.
 */
function generate(): { all: string; icons: Map<string, string> } {
  const files = readdirSync(SOURCE)
    .filter((file) => file.endsWith(".svg"))
    .sort();
  const all = [HEADER, ""];
  const icons = new Map<string, string>();
  for (const file of files) {
    const name = file.replace(/\.svg$/, "");
    const shapes = parseIconSvg(readFileSync(new URL(file, SOURCE), "utf8"));
    all.push(`export { ${componentName(name)} } from "./bulk/${name}";`);
    icons.set(
      `${name}.ts`,
      [
        HEADER,
        'import { createIcon } from "../icon";',
        "",
        // Marked pure so a page that does not use it does not ship it.
        `export const ${componentName(name)} = /*#__PURE__*/ createIcon(${JSON.stringify(name)}, ${JSON.stringify(shapes)});`,
        "",
      ].join("\n"),
    );
  }
  return { all: `${all.join("\n")}\n`, icons };
}

/** The per-icon modules there now, by file name. */
function written(): Map<string, string> {
  return new Map(
    readdirSync(ICONS)
      .sort()
      .map((file) => [file, readFileSync(new URL(file, ICONS), "utf8")]),
  );
}

describe("the bulk icon set", () => {
  // Rewrites the generated files after the SVGs change: UPDATE_ICONS=1 pnpm test.
  it("matches the SVG files it was made from", () => {
    const expected = generate();
    if (process.env.UPDATE_ICONS) {
      rmSync(ICONS, { recursive: true, force: true });
      writeFileSync(GENERATED, expected.all);
      mkdirSync(ICONS);
      for (const [file, text] of expected.icons)
        writeFileSync(new URL(file, ICONS), text);
    }

    expect(readFileSync(GENERATED, "utf8")).toBe(expected.all);
    expect(written()).toEqual(expected.icons);
  });

  it("marks every icon as safe to leave out when unused", () => {
    const icons = [...written().values()].flatMap(
      (text) => text.match(/= .*createIcon\(/g) ?? [],
    );

    expect(icons).toHaveLength(180);
    expect(icons.every((icon) => icon.includes("/*#__PURE__*/"))).toBe(true);
  });

  it("names the icons from their own modules only, with nothing else in between", () => {
    const lines = readFileSync(GENERATED, "utf8")
      .split("\n")
      .filter((line) => line !== "" && !line.startsWith("//"));

    expect(
      lines.every((line) =>
        /^export \{ [A-Za-z0-9]+Icon \} from "\.\/bulk\/[a-z0-9-]+";$/.test(
          line,
        ),
      ),
    ).toBe(true);
  });

  it("is imported icon by icon, so no page's scripts hold another page's icons", () => {
    // Only the page that shows the whole set may name it whole; tests run in Node.
    const SRC = new URL("../../", import.meta.url);
    const files = (readdirSync(SRC, { recursive: true }) as string[]).filter(
      (file) =>
        /\.tsx?$/.test(file) &&
        !/\.test\.tsx?$/.test(file) &&
        file !== "app/design/icons/page.tsx" &&
        file !== "components/icons/bulk.generated.ts",
    );
    const whole = files.filter((file) =>
      /from "[^"]*bulk\.generated"/.test(
        readFileSync(new URL(file, SRC), "utf8"),
      ),
    );

    expect(files.length).toBeGreaterThan(100);
    expect(whole).toEqual([]);
  });

  it("has all 180 icons of the set", () => {
    expect(Object.keys(bulk)).toHaveLength(180);
  });

  it("names every icon so it can be found", () => {
    expect(bulk.MagnifierIcon.displayName).toBe("MagnifierIcon");
  });
});
