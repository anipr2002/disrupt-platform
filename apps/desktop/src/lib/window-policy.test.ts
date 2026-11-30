import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The desktop window's security policy (`src-tauri/tauri.conf.json`) applies only in a
 * production build, so nothing else run here would notice a source missing from it.
 * Each source below was found missing in a production build once.
 */
const policy = (
  JSON.parse(
    readFileSync(join(__dirname, "../../src-tauri/tauri.conf.json"), "utf8"),
  ) as { app: { security: { csp: Record<string, string> } } }
).app.security.csp;

const sources = (directive: string) => (policy[directive] ?? "").split(/\s+/);

describe("the desktop window's security policy", () => {
  it("lets the page fetch the blob: URLs it makes, as three.js does for a glTF's textures", () => {
    // In the app's WebKit, whose user agent names no Safari, GLTFLoader reads a
    // model's embedded pictures with ImageBitmapLoader, which fetch()es a blob: URL;
    // without this the robot's meshes draw untextured.
    expect(sources("connect-src")).toContain("blob:");
  });

  it("still lets the page reach no address but this computer's", () => {
    expect(
      sources("connect-src").filter(
        (source) =>
          !["'self'", "ipc:", "http://ipc.localhost", "blob:"].includes(source),
      ),
    ).toEqual(["ws://127.0.0.1:*"]);
  });
});
