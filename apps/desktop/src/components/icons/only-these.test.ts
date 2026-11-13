import { readdirSync, readFileSync, statSync } from "node:fs";
import { describe, expect, it } from "vitest";

/** Packages that ship icons. The app uses Neaticons' bulk set and nothing else. */
const ICON_LIBRARIES = [
  "lucide-react",
  "@heroicons/react",
  "react-icons",
  "@radix-ui/react-icons",
  "@phosphor-icons/react",
  "@tabler/icons-react",
  "@hugeicons/react",
];

const SRC = new URL("../../", import.meta.url);

function sourceFiles(dir: URL): URL[] {
  return readdirSync(dir).flatMap((entry) => {
    const path = new URL(entry, dir);
    if (statSync(path).isDirectory())
      return sourceFiles(new URL(`${entry}/`, dir));
    return /\.(ts|tsx)$/.test(entry) ? [path] : [];
  });
}

describe("icons", () => {
  it("come only from the Neaticons bulk set", () => {
    const offending = sourceFiles(SRC)
      .filter((file) => !file.pathname.endsWith("only-these.test.ts"))
      .filter((file) => {
        const text = readFileSync(file, "utf8");
        return ICON_LIBRARIES.some((library) => text.includes(`"${library}`));
      })
      .map((file) => file.pathname.split("/src/")[1]);

    expect(offending).toEqual([]);
  });

  it("are not installed from any other icon library", () => {
    const manifest = JSON.parse(
      readFileSync(new URL("../../../package.json", import.meta.url), "utf8"),
    );
    const installed = Object.keys({
      ...manifest.dependencies,
      ...manifest.devDependencies,
    });

    expect(installed.filter((name) => ICON_LIBRARIES.includes(name))).toEqual(
      [],
    );
  });
});
