import { describe, expect, it } from "vitest";
import { LATEST, REPO, versionNote } from "./site";

describe("versionNote", () => {
  it("should name the version as a sentence", () => {
    expect(versionNote("0.1.0-alpha.2")).toBe("Version 0.1.0-alpha.2.");
  });

  it("should say nothing when the version is unknown", () => {
    expect(versionNote("")).toBe("");
  });
});

describe("LATEST", () => {
  it("should point at the repository's latest release", () => {
    expect(LATEST).toBe(`${REPO}/releases/latest`);
  });
});
