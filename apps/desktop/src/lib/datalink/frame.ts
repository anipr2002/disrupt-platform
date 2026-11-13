/**
 * Decoder for the binary frame the engine sends.
 *
 * The layout is defined in `crates/engine/src/wire.rs`; the two must change together.
 * Everything is little endian and 4-byte aligned, so each series' data is exposed as a
 * `Float32Array` view straight onto the received buffer, with no copying.
 */

const MAGIC = 0x31524644; // "DFR1"
const HEADER_LEN = 32;
const SERIES_HEADER_LEN = 8;

export interface FrameSeries {
  signalId: number;
  /** `[min0, max0, min1, max1, …]`, one pair per bucket. `NaN` marks an empty bucket. */
  minMax: Float32Array;
}

export interface Frame {
  requestId: number;
  /** Window start, nanoseconds since the Unix epoch. */
  t0Ns: bigint;
  /** Window end (exclusive), nanoseconds since the Unix epoch. */
  t1Ns: bigint;
  buckets: number;
  series: FrameSeries[];
  /** Size of the encoded frame, for diagnostics. */
  byteLength: number;
}

export function decodeFrame(buffer: ArrayBuffer): Frame {
  if (buffer.byteLength < HEADER_LEN) {
    throw new Error(`frame too short: ${buffer.byteLength} bytes`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== MAGIC) {
    throw new Error(`not a frame: magic 0x${magic.toString(16)}`);
  }

  const seriesCount = view.getUint32(24, true);
  const buckets = view.getUint32(28, true);
  const seriesLen = SERIES_HEADER_LEN + buckets * 8;
  const expected = HEADER_LEN + seriesCount * seriesLen;
  if (buffer.byteLength !== expected) {
    throw new Error(
      `frame length ${buffer.byteLength} does not match header (${expected})`,
    );
  }

  const series: FrameSeries[] = [];
  for (let i = 0; i < seriesCount; i++) {
    const offset = HEADER_LEN + i * seriesLen;
    series.push({
      signalId: view.getUint32(offset, true),
      minMax: new Float32Array(buffer, offset + SERIES_HEADER_LEN, buckets * 2),
    });
  }

  return {
    requestId: view.getUint32(4, true),
    t0Ns: view.getBigInt64(8, true),
    t1Ns: view.getBigInt64(16, true),
    buckets,
    series,
    byteLength: buffer.byteLength,
  };
}
