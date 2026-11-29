/**
 * Decoder for a panel processor's binary answer: bulk data such as pixels or points.
 *
 * The layout is defined in `crates/datalink/src/source.rs`; the two must change
 * together. Little endian: the magic `DPA1`, the request's id (u32), the source's epoch
 * when asked (u64), then the processor's own bytes.
 */

const MAGIC = 0x31415044; // "DPA1"
const HEADER_LEN = 16;

export interface BinaryAnswer {
  requestId: number;
  epoch: number;
  /** The processor's bytes, laid out as it and its panel agree. */
  bytes: ArrayBuffer;
}

/** Whether `data` is a processor's binary answer. */
export function isAnswer(data: ArrayBuffer): boolean {
  return (
    data.byteLength >= HEADER_LEN &&
    new DataView(data).getUint32(0, true) === MAGIC
  );
}

export function decodeAnswer(data: ArrayBuffer): BinaryAnswer {
  const view = new DataView(data);
  if (data.byteLength < HEADER_LEN || view.getUint32(0, true) !== MAGIC)
    throw new Error("not a processor's answer");
  return {
    requestId: view.getUint32(4, true),
    epoch: Number(view.getBigUint64(8, true)),
    bytes: data.slice(HEADER_LEN),
  };
}
