/**
 * The timeline processor's answer of counts (`DTL2`, written by
 * `crates/live/src/processor/timeline/mod.rs`): for each track asked about, how many of
 * its messages fall in each equal column of a stretch of time, where it went quiet, and
 * for a log, the most severe level in each column. Counts and levels are read in place,
 * without copying.
 */

/** A stretch in which a topic went quiet, in nanoseconds since 1970. */
export interface Gap {
  fromNs: bigint;
  toNs: bigint;
  /** The topic's usual period then. */
  periodNs: bigint;
}

/** One track of an answer. */
export interface CountedTrack {
  /** Messages in each column. */
  counts: Uint32Array;
  /** Messages in the whole stretch. */
  total: number;
  gaps: Gap[];
  /**
   * For a log, the most severe level in each column: 1 debug, 2 info, 3 warn, 4 error,
   * 5 fatal, 0 where it said nothing. Null for any other topic.
   */
  levels: Uint8Array | null;
  /** A log whose levels are still being read. */
  readingLevels: boolean;
}

/** An answer of counts. */
export interface Density {
  fromNs: bigint;
  toNs: bigint;
  columns: number;
  tracks: CountedTrack[];
}

const MAGIC = "DTL2";
const HAS_LEVELS = 1;
const READING_LEVELS = 2;
const HEADER = 32;

/** Reads an answer of counts; throws on bytes that are not one. */
export function readDensity(buffer: ArrayBuffer): Density {
  const view = new DataView(buffer);
  if (buffer.byteLength < HEADER) throw new Error(`too short for ${MAGIC}`);
  const magic = String.fromCharCode(
    view.getUint8(0),
    view.getUint8(1),
    view.getUint8(2),
    view.getUint8(3),
  );
  if (magic !== MAGIC)
    throw new Error(`not ${MAGIC} but ${JSON.stringify(magic)}`);
  const columns = view.getUint32(4, true);
  const count = view.getUint32(8, true);
  const fromNs = view.getBigUint64(16, true);
  const toNs = view.getBigUint64(24, true);
  const tracks: CountedTrack[] = [];
  let at = HEADER;
  for (let t = 0; t < count; t++) {
    if (at + 16 + columns * 4 > buffer.byteLength)
      throw new Error(`${MAGIC} ends inside a track`);
    const gapCount = view.getUint32(at, true);
    const total = view.getUint32(at + 4, true);
    const flags = view.getUint32(at + 8, true);
    at += 16;
    const counts = new Uint32Array(buffer, at, columns);
    at += columns * 4;
    let levels: Uint8Array | null = null;
    if (flags & HAS_LEVELS) {
      const padded = Math.ceil(columns / 4) * 4;
      if (at + padded > buffer.byteLength)
        throw new Error(`${MAGIC} ends inside a track's levels`);
      levels = new Uint8Array(buffer, at, columns);
      at += padded;
    }
    if (at + gapCount * 24 > buffer.byteLength)
      throw new Error(`${MAGIC} ends inside a track's gaps`);
    const gaps: Gap[] = [];
    for (let g = 0; g < gapCount; g++) {
      gaps.push({
        fromNs: view.getBigUint64(at, true),
        toNs: view.getBigUint64(at + 8, true),
        periodNs: view.getBigUint64(at + 16, true),
      });
      at += 24;
    }
    tracks.push({
      counts,
      total,
      gaps,
      levels,
      readingLevels: (flags & READING_LEVELS) !== 0,
    });
  }
  return { fromNs, toNs, columns, tracks };
}
