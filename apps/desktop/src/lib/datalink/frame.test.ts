import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodeFrame } from "./frame";
import { buildFrame } from "./frame.testing";

/** Bytes written by the engine's own encoder; see the fixture test in `wire.rs`. */
function engineFixture(): ArrayBuffer {
  const file = readFileSync(
    new URL("../../../../../crates/engine/fixtures/frame.bin", import.meta.url),
  );
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("decodeFrame, given bytes from the engine's encoder", () => {
  it("reads the header", () => {
    const frame = decodeFrame(engineFixture());

    expect({
      requestId: frame.requestId,
      t0Ns: frame.t0Ns,
      t1Ns: frame.t1Ns,
      extent: frame.extent,
      buckets: frame.buckets,
      byteLength: frame.byteLength,
    }).toEqual({
      requestId: 7,
      // Larger than a JavaScript number can hold exactly, which is why it is a bigint.
      t0Ns: BigInt("1763000000123456789"),
      t1Ns: BigInt("1763000001123456789"),
      extent: {
        oldestNs: BigInt("1762999400000000000"),
        newestNs: BigInt("1763000001123456788"),
      },
      buckets: 4,
      byteLength: 48 + 3 * 12 + (4 + 3 + 0) * 8,
    });
  });

  it("reads a series of buckets, with its empty bucket and its interruption", () => {
    const [series] = decodeFrame(engineFixture()).series;

    expect({ ...series, pairs: Array.from(series.pairs) }).toEqual({
      signalId: 3,
      form: "buckets",
      pairs: [
        -1.5,
        2.5,
        Number.NaN,
        Number.NaN,
        Number.POSITIVE_INFINITY,
        Number.NEGATIVE_INFINITY,
        0.25,
        0.25,
      ],
    });
  });

  it("reads a series of points, with positions outside the window and a NaN", () => {
    const series = decodeFrame(engineFixture()).series[1];

    expect({ ...series, pairs: Array.from(series.pairs) }).toEqual({
      signalId: 9,
      form: "points",
      pairs: [-0.5, 1, 0.25, Number.NaN, 1.5, -2],
    });
  });

  it("reads a series with no data", () => {
    const series = decodeFrame(engineFixture()).series[2];

    expect({ ...series, pairs: Array.from(series.pairs) }).toEqual({
      signalId: 11,
      form: "points",
      pairs: [],
    });
  });
});

describe("decodeFrame", () => {
  it("reports no extent when the engine says nothing is stored", () => {
    const frame = decodeFrame(buildFrame({ series: [] }));

    expect(frame.extent).toBeNull();
  });

  it("reads the extent of the stored data", () => {
    const frame = decodeFrame(
      buildFrame({
        extent: { oldestNs: BigInt(250), newestNs: BigInt(1999) },
        series: [],
      }),
    );

    expect(frame.extent).toEqual({
      oldestNs: BigInt(250),
      newestNs: BigInt(1999),
    });
  });

  it("reads a frame with no series", () => {
    const frame = decodeFrame(buildFrame({ series: [] }));

    expect(frame.series).toEqual([]);
  });

  it("exposes pairs as a view onto the received buffer, without copying", () => {
    const buffer = buildFrame({
      series: [{ signalId: 1, form: 0, pairs: [1, 2] }],
    });

    const frame = decodeFrame(buffer);

    expect(frame.series[0].pairs.buffer).toBe(buffer);
  });

  it("rejects a buffer shorter than the header", () => {
    expect(() => decodeFrame(new ArrayBuffer(47))).toThrow(/too short/);
  });

  it("rejects a buffer that does not start with the magic number", () => {
    const buffer = buildFrame({ series: [] });
    new DataView(buffer).setUint32(0, 0x32524644, true); // the previous format, "DFR2"

    expect(() => decodeFrame(buffer)).toThrow(/not a frame/);
  });

  it("rejects a frame that ends inside a series header", () => {
    const whole = buildFrame({
      series: [{ signalId: 1, form: 0, pairs: [1, 2] }],
    });

    expect(() => decodeFrame(whole.slice(0, 48 + 8))).toThrow(
      /inside the header of series 0/,
    );
  });

  it("rejects a frame that ends inside a series' data", () => {
    const whole = buildFrame({
      series: [{ signalId: 1, form: 0, pairs: [1, 2, 3, 4] }],
    });

    expect(() => decodeFrame(whole.slice(0, whole.byteLength - 4))).toThrow(
      /inside the data of series 0/,
    );
  });

  it("rejects a series in a form it does not know", () => {
    const buffer = buildFrame({
      series: [{ signalId: 1, form: 2, pairs: [1, 2] }],
    });

    expect(() => decodeFrame(buffer)).toThrow(/unknown form 2/);
  });

  it("rejects bytes left over after the last series", () => {
    const whole = buildFrame({
      series: [{ signalId: 1, form: 0, pairs: [1, 2] }],
    });
    const padded = new Uint8Array(whole.byteLength + 4);
    padded.set(new Uint8Array(whole));

    expect(() => decodeFrame(padded.buffer)).toThrow(
      /4 bytes after its last series/,
    );
  });
});
