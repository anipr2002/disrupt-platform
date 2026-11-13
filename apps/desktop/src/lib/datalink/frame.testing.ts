/**
 * Builds encoded frames for tests, following the layout in `crates/engine/src/wire.rs`.
 *
 * This is a second, independent writer of the format. The decoder is also tested
 * against bytes produced by the engine itself (see `frame.test.ts`), so a mistake here
 * cannot hide a real disagreement between the two sides.
 */

export interface TestSeries {
  signalId: number;
  /** 0 for buckets, 1 for points; any other number to test rejection. */
  form: number;
  pairs: number[];
}

export interface TestFrame {
  requestId?: number;
  t0Ns?: bigint;
  t1Ns?: bigint;
  /** Oldest and newest stored sample; leave out for "nothing stored". */
  extent?: { oldestNs: bigint; newestNs: bigint };
  buckets?: number;
  series: TestSeries[];
}

export function buildFrame(frame: TestFrame): ArrayBuffer {
  const length = frame.series.reduce(
    (total, series) => total + 12 + series.pairs.length * 4,
    48,
  );
  const buffer = new ArrayBuffer(length);
  const view = new DataView(buffer);
  view.setUint32(0, 0x33524644, true);
  view.setUint32(4, frame.requestId ?? 0, true);
  view.setBigInt64(8, frame.t0Ns ?? BigInt(0), true);
  view.setBigInt64(16, frame.t1Ns ?? BigInt(1), true);
  // An oldest time after the newest is how the format says "nothing stored".
  const i64Max = BigInt("9223372036854775807");
  view.setBigInt64(24, frame.extent?.oldestNs ?? i64Max, true);
  view.setBigInt64(32, frame.extent?.newestNs ?? -i64Max - BigInt(1), true);
  view.setUint32(40, frame.series.length, true);
  view.setUint32(44, frame.buckets ?? 0, true);

  let offset = 48;
  for (const series of frame.series) {
    view.setUint32(offset, series.signalId, true);
    view.setUint32(offset + 4, series.form, true);
    view.setUint32(offset + 8, series.pairs.length / 2, true);
    offset += 12;
    for (const value of series.pairs) {
      view.setFloat32(offset, value, true);
      offset += 4;
    }
  }
  return buffer;
}
