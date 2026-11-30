import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { readDensity } from "./density";

/** The bytes `crates/live/src/processor/timeline/mod.rs` writes, in its own fixture test. */
function fixture(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/live/fixtures/answers/timeline.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(
    file.byteOffset,
    file.byteOffset + file.byteLength,
  ) as ArrayBuffer;
}

const FROM = 1_700_000_000_123_456_789n;

describe("readDensity", () => {
  it("should read the stretch and columns the encoder wrote", () => {
    const density = readDensity(fixture());
    expect(density.fromNs).toBe(FROM);
    expect(density.toNs).toBe(FROM + 5_000_000_000n);
    expect(density.columns).toBe(5);
    expect(density.tracks).toHaveLength(4);
  });

  it("should read each track's counts and total", () => {
    const [first, second] = readDensity(fixture()).tracks;
    expect([...first.counts]).toEqual([0, 3, 70_000, 1, 0]);
    expect(first.total).toBe(70_004);
    expect([...second.counts]).toEqual([9, 9, 9, 9, 9]);
    expect(second.total).toBe(45);
  });

  it("should read gaps to the nanosecond", () => {
    const [first, second] = readDensity(fixture()).tracks;
    expect(first.gaps).toEqual([
      {
        fromNs: FROM + 1n,
        toNs: FROM + 2_000_000_001n,
        periodNs: 10_000_000n,
      },
      { fromNs: FROM + 3n, toNs: FROM + 4n, periodNs: 1n },
    ]);
    expect(second.gaps).toEqual([]);
  });

  it("should read a log's most severe level in each column, and no levels for others", () => {
    const [first, , log, reading] = readDensity(fixture()).tracks;
    expect(first.levels).toBeNull();
    expect(first.readingLevels).toBe(false);
    expect([...(log.levels ?? [])]).toEqual([2, 0, 5, 0, 3]);
    expect([...log.counts]).toEqual([1, 0, 4, 0, 2]);
    expect(reading.levels).toBeNull();
    expect(reading.readingLevels).toBe(true);
    expect([...reading.counts]).toEqual([0, 1, 0, 0, 0]);
  });

  it("should refuse bytes that are not an answer of counts", () => {
    const bytes = new Uint8Array(fixture());
    bytes[3] = "1".charCodeAt(0);
    expect(() => readDensity(bytes.buffer)).toThrow(/not DTL2 but "DTL1"/);
  });

  it("should refuse an answer cut short", () => {
    expect(() => readDensity(fixture().slice(0, 60))).toThrow(/ends inside/);
  });
});
