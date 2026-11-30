/**
 * A take of the `user_scripts` processor (`crates/live/src/processor/scripts.rs`, which
 * documents the layout): the scripts' input messages, decoded, with each byte array a
 * `Uint8Array` over the answer's own bytes, as Foxglove hands a script its messages.
 */

/** The event a script is given, as Foxglove gives it. */
export interface InputEvent {
  topic: string;
  receiveTime: { sec: number; nsec: number };
  datatype: string;
  message: unknown;
}

/** A take, read. */
export interface Take {
  /** The processors' epoch these messages belong to. */
  epoch: number;
  /** Times the processors started over; a change means start the scripts over. */
  restarts: number;
  /** The scripts' output topics some panel wants now. */
  wanted: string[];
  /** Messages left out so far because the page did not keep up. */
  dropped: number;
  events: InputEvent[];
}

/** `DUS1`, little endian. */
export const TAKE_MAGIC = 0x31535544;

/** `value` with each `{"$bytes":[offset,length]}` made a view of `blob`. */
function withBytes(value: unknown, blob: Uint8Array): unknown {
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i++) value[i] = withBytes(value[i], blob);
    return value;
  }
  if (typeof value !== "object" || value === null) return value;
  const record = value as Record<string, unknown>;
  const at = record.$bytes;
  if (
    Array.isArray(at) &&
    at.length === 2 &&
    Object.keys(record).length === 1
  ) {
    return blob.subarray(
      at[0] as number,
      (at[0] as number) + (at[1] as number),
    );
  }
  for (const key of Object.keys(record))
    record[key] = withBytes(record[key], blob);
  return record;
}

/** Reads a take from the processor's bytes. */
export function readTake(buffer: ArrayBuffer): Take {
  const view = new DataView(buffer);
  if (buffer.byteLength < 8 || view.getUint32(0, true) !== TAKE_MAGIC) {
    throw new Error("not a take of user scripts' messages");
  }
  const length = view.getUint32(4, true);
  const header = JSON.parse(
    new TextDecoder().decode(new Uint8Array(buffer, 8, length)),
  ) as Take;
  const blob = new Uint8Array(buffer, 8 + length);
  for (const event of header.events) {
    event.message = withBytes(event.message, blob);
  }
  return header;
}

/** A receive time in nanoseconds. */
export function timeNs(time: { sec: number; nsec: number }): bigint {
  return BigInt(time.sec) * 1_000_000_000n + BigInt(time.nsec);
}
