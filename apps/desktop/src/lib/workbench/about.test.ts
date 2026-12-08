import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/**
 * macOS's About window is Tauri's own, filled from `tauri.conf.json`: the name, the
 * version and the line under them, which credits the typeface the name is set in, as
 * its licence asks.
 */
const config = JSON.parse(
  readFileSync(
    new URL("../../../src-tauri/tauri.conf.json", import.meta.url),
    "utf8",
  ),
) as { productName: string; bundle: { copyright?: string } };

describe("the About window", () => {
  it("credits Allo and its licence under the app's name", () => {
    expect(config.productName).toBe("Disrupt");
    expect(config.bundle.copyright).toContain("Allo by Josh Puckett");
    expect(config.bundle.copyright).toContain("SIL Open Font License 1.1");
  });
});
