/**
 * Decoder for the binary frame the engine sends.
 *
 * The layout is defined in `crates/engine/src/wire.rs`; the two must change together.
 * Everything is little endian and 4-byte aligned, so each series' data is exposed as a
 * `Float32Array` view straight onto the received buffer, with no copying.
 */

const MAGIC = 0x33524644; // "DFR3"
const HEADER_LEN = 48;
const SERIES_HEADER_LEN = 12;
const FORM_BUCKETS = 0;
const FORM_POINTS = 1;

/**
 * One signal's data for the window, in one of two forms. The engine picks the form:
 * buckets when the window holds more samples than buckets, points when it holds fewer.
 */
export type FrameSeries =
  | {
      signalId: number;
      form: "buckets";
      /**
       * `[min0, max0, min1, max1, …]`, one pair per bucket. An empty bucket holds
       * `NaN` twice and may be drawn across. A bucket holding `+Infinity, -Infinity`
       * says the signal was interrupted there and must not be drawn across.
       */
      pairs: Float32Array;
    }
  | {
      signalId: number;
      form: "points";
      /**
       * `[x0, value0, x1, value1, …]`, one pair per sample in time order. `x` is the
       * position in the window, 0 at its start and 1 at its end; the first and last
       * pairs may lie outside that range so a line can reach the edges. A `NaN` value
       * marks an interruption.
       */
      pairs: Float32Array;
    };

export interface Frame {
  requestId: number;
  /** Window start, nanoseconds since the Unix epoch. */
  t0Ns: bigint;
  /** Window end (exclusive), nanoseconds since the Unix epoch. */
  t1Ns: bigint;
  /**
   * The oldest and newest samples the engine still holds for these signals, or null
   * when it holds none. A view cannot usefully be moved outside this range.
   */
  extent: { oldestNs: bigint; newestNs: bigint } | null;
  /** How many buckets the window was divided into. */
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

  // An oldest time after the newest is how the engine says "nothing stored".
  const oldestNs = view.getBigInt64(24, true);
  const newestNs = view.getBigInt64(32, true);
  const seriesCount = view.getUint32(40, true);
  const series: FrameSeries[] = [];
  let offset = HEADER_LEN;
  for (let i = 0; i < seriesCount; i++) {
    if (offset + SERIES_HEADER_LEN > buffer.byteLength) {
      throw new Error(`frame ends inside the header of series ${i}`);
    }
    const signalId = view.getUint32(offset, true);
    const form = view.getUint32(offset + 4, true);
    const pairCount = view.getUint32(offset + 8, true);
    const start = offset + SERIES_HEADER_LEN;
    if (start + pairCount * 8 > buffer.byteLength) {
      throw new Error(`frame ends inside the data of series ${i}`);
    }
    if (form !== FORM_BUCKETS && form !== FORM_POINTS) {
      throw new Error(`series ${i} has unknown form ${form}`);
    }
    series.push({
      signalId,
      form: form === FORM_BUCKETS ? "buckets" : "points",
      pairs: new Float32Array(buffer, start, pairCount * 2),
    });
    offset = start + pairCount * 8;
  }
  if (offset !== buffer.byteLength) {
    throw new Error(
      `frame has ${buffer.byteLength - offset} bytes after its last series`,
    );
  }

  return {
    requestId: view.getUint32(4, true),
    t0Ns: view.getBigInt64(8, true),
    t1Ns: view.getBigInt64(16, true),
    extent: oldestNs > newestNs ? null : { oldestNs, newestNs },
    buckets: view.getUint32(44, true),
    series,
    byteLength: buffer.byteLength,
  };
}
