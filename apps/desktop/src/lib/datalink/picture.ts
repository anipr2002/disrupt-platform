/**
 * Decoder for the binary message that carries one camera picture.
 *
 * The layout is defined in `crates/datalink/src/picture.rs`; the two must change
 * together. A picture is told apart from a frame by its first four bytes.
 */

const MAGIC = 0x31435044; // "DPC1"
const HEADER_LEN = 20;

/** A box's left, top, right and bottom edges. */
export type Edges = [number, number, number, number];

/** Something a vision service found in a picture, with a box around it. */
export interface Detection {
  label: string;
  /** How sure the service is, from 0 to 1. */
  confidence: number;
  /** The box in the picture's pixels, when the service gave all four edges. */
  pixels: Edges | null;
  /** The box as fractions of the picture's width and height, likewise. */
  fractions: Edges | null;
}

/** A label a vision service gave the whole picture. */
export interface Classification {
  label: string;
  /** How sure the service is, from 0 to 1. */
  confidence: number;
}

/** What one vision service found in the picture it took. */
export interface Vision {
  /** The service, by its name in the machine's configuration. */
  service: string;
  detections: Detection[];
  classifications: Classification[];
  /** Why it found nothing, when it failed; the picture is then the camera's own. */
  problem: string | null;
}

/** One picture from a camera, still encoded as the camera sent it. */
export interface Picture {
  requestId: number;
  /** When it was taken, nanoseconds since the Unix epoch, by this computer's clock. */
  tNs: bigint;
  /** The camera's sensor it came from, such as `color`. Often empty. */
  source: string;
  /** How `bytes` are encoded, such as `image/jpeg`. */
  mime: string;
  /** Every sensor the camera answered with, so another can be asked for. */
  sources: string[];
  /** The encoded picture, a view onto the received message. */
  bytes: Uint8Array;
  /** What a vision service found in it, when one took it; else null. */
  vision: Vision | null;
}

/** Whether `buffer` is a picture message rather than a frame. */
export function isPicture(buffer: ArrayBuffer): boolean {
  return (
    buffer.byteLength >= 4 && new DataView(buffer).getUint32(0, true) === MAGIC
  );
}

export function decodePicture(buffer: ArrayBuffer): Picture {
  if (buffer.byteLength < HEADER_LEN) {
    throw new Error(`picture too short: ${buffer.byteLength} bytes`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== MAGIC) {
    throw new Error(`not a picture: magic 0x${magic.toString(16)}`);
  }
  const headerLen = view.getUint32(16, true);
  if (HEADER_LEN + headerLen > buffer.byteLength) {
    throw new Error("picture ends inside its header");
  }
  const header = JSON.parse(
    new TextDecoder().decode(new Uint8Array(buffer, HEADER_LEN, headerLen)),
  ) as { source: string; mime: string; sources: string[]; vision?: Vision };
  return {
    requestId: view.getUint32(4, true),
    tNs: view.getBigInt64(8, true),
    source: header.source,
    mime: header.mime,
    sources: header.sources,
    bytes: new Uint8Array(buffer, HEADER_LEN + headerLen),
    vision: header.vision ?? null,
  };
}
