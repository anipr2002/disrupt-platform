import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { checkDefinition } from "../check-definition";
import userScripts from ".";

describe("the User Scripts panel's definition", () => {
  it("holds what every panel's must, under Foxglove's type", () => {
    checkDefinition(userScripts);
    expect(userScripts.type).toBe("NodePlayground");
    expect(userScripts.sources).not.toContain("machine");
  });

  it("checks scripts against JavaScript's declarations from the TypeScript installed", () => {
    // `node scripts/make-script-lib.mjs` writes them again after TypeScript changes.
    const script = fileURLToPath(
      new URL("../../../scripts/make-script-lib.mjs", import.meta.url),
    );

    expect(() => execFileSync("node", [script, "--check"])).not.toThrow();
  });
});
