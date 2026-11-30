import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { Pacer, readFilm, slotsFor } from "./film";

/** The bytes `crates/live/src/processor/timeline/film.rs` writes, in its own fixture test. */
function fixture(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/live/fixtures/answers/film.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(
    file.byteOffset,
    file.byteOffset + file.byteLength,
  ) as ArrayBuffer;
}

const T = 1_700_000_000_123_456_789n;

describe("readFilm", () => {
  it("should read each slot's picture time to the nanosecond", () => {
    expect(readFilm(fixture()).slots).toEqual([0n, T, T + 1n]);
  });

  it("should read pixels and a keyframe with its codec, past the padding", () => {
    const [pixels, key] = readFilm(fixture()).pictures;
    expect(pixels.kind).toBe("pixels");
    if (pixels.kind !== "pixels") return;
    expect([pixels.logNs, pixels.width, pixels.height]).toEqual([T, 2, 1]);
    expect([...pixels.data]).toEqual([255, 0, 0, 255, 0, 0, 255, 255]);
    expect(key.kind).toBe("key");
    if (key.kind !== "key") return;
    expect(key.logNs).toBe(T + 1n);
    expect(key.codec).toBe("avc1.42c00d");
    expect([...key.data]).toEqual([0, 0, 0, 1, 9, 16, 0]);
  });

  it("should say whether a video's keyframes are still being found", () => {
    expect(readFilm(fixture()).finding).toBe(false);
    const bytes = new Uint8Array(fixture());
    bytes[12] = 1;
    expect(readFilm(bytes.buffer).finding).toBe(true);
  });

  it("should refuse what is not an answer of pictures, or is cut short", () => {
    const bytes = new Uint8Array(fixture());
    bytes[0] = "X".charCodeAt(0);
    expect(() => readFilm(bytes.buffer)).toThrow(/not DFS1/);
    expect(() => readFilm(fixture().slice(0, 80))).toThrow(/ends inside/);
  });
});

describe("slotsFor", () => {
  it("should place slots a picture wide on a grid of time", () => {
    // 100 ms over 100 px: slots 20 px wide are 20 ms apart.
    const slots = slotsFor({ startMs: 0, spanMs: 100 }, 100, 20);
    expect(slots.stepMs).toBe(20);
    expect(slots.ms).toEqual([0, 20, 40, 60, 80]);
  });

  it("should keep the slots it had when the view moves sideways", () => {
    const moved = slotsFor({ startMs: 30, spanMs: 100 }, 100, 20);
    // From the slot the left edge is in, past the right edge.
    expect(moved.ms).toEqual([20, 40, 60, 80, 100, 120]);
  });
});

describe("Pacer", () => {
  it("should let one question go at a time, no sooner than its gap after the last", () => {
    const pacer = new Pacer(100);
    expect(pacer.ready(0)).toBe(true);
    pacer.start(0);
    expect(pacer.ready(500)).toBe(false);
    pacer.done();
    expect(pacer.ready(50)).toBe(false);
    expect(pacer.ready(100)).toBe(true);
  });
});
