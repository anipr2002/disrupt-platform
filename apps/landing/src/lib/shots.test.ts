import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { HERO, heroVideo, SMALL_UNTIL } from "./shots";

const PUBLIC = join(__dirname, "..", "..", "public");

/** A WebP file's width and height, from its first chunk. */
function webpSize(bytes: Buffer): { width: number; height: number } {
  if (bytes.toString("ascii", 0, 4) !== "RIFF") throw new Error("not RIFF");
  if (bytes.toString("ascii", 8, 12) !== "WEBP") throw new Error("not WebP");
  const chunk = bytes.toString("ascii", 12, 16);
  if (chunk === "VP8 ") {
    return {
      width: bytes.readUInt16LE(26) & 0x3fff,
      height: bytes.readUInt16LE(28) & 0x3fff,
    };
  }
  if (chunk === "VP8L") {
    const bits = bytes.readUInt32LE(21);
    return { width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
  }
  if (chunk === "VP8X") {
    return {
      width: bytes.readUIntLE(24, 3) + 1,
      height: bytes.readUIntLE(27, 3) + 1,
    };
  }
  throw new Error(`unknown chunk ${chunk}`);
}

describe("the hero", () => {
  it("should have the hero's videos and its first frame at the window's shape", () => {
    for (const file of [HERO.video, HERO.small, HERO.poster]) {
      expect(existsSync(join(PUBLIC, file))).toBe(true);
    }
    const poster = webpSize(readFileSync(join(PUBLIC, HERO.poster)));
    expect(poster.width / poster.height).toBeCloseTo(
      HERO.width / HERO.height,
      2,
    );
  });
});

describe("heroVideo", () => {
  it("should give a narrow screen the small video", () => {
    expect(heroVideo(390)).toBe(HERO.small);
    expect(heroVideo(SMALL_UNTIL)).toBe(HERO.small);
  });

  it("should give a wider screen the large video", () => {
    expect(heroVideo(SMALL_UNTIL + 1)).toBe(HERO.video);
    expect(heroVideo(1440)).toBe(HERO.video);
  });
});
