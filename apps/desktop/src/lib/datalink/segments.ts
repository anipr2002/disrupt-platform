/**
 * Decoder for the binary message that carries what a vision service found in 3D,
 * thinned for a view.
 *
 * The layout is defined in `crates/datalink/src/segments.rs`; the two must change
 * together. Segments are told apart from a frame, a picture or a cloud by their first
 * four bytes.
 */

import type { Geometry } from "../scene/frame-system";

const MAGIC = 0x31475344; // "DSG1"
const HEADER_LEN = 20;

/** One object a vision service found, as the engine sends it. */
export interface SegmentObject {
  /** What the service calls it, or empty when it gave no label. */
  label: string;
  /** The frame its points and shapes are in: the camera's, as viam-server names it. */
  frame: string;
  /** The shapes around it, in millimetres in that frame, usually one labelled box. */
  geometries: Geometry[];
  /** How many of its points are sent. */
  count: number;
  /** How many points it had before they were thinned. */
  of: number;
  /** The edge of the voxels each point stands for, in metres; 0 when none was left out. */
  voxelM: number;
  /** x, y and z of each of its points in metres, a view onto the received message. */
  positions: Float32Array;
}

/** Everything one vision service found in one camera's view at one moment. */
export interface Segments {
  requestId: number;
  /** When they were taken, nanoseconds since the Unix epoch, by this computer's clock. */
  tNs: bigint;
  /** The vision service that found them. */
  service: string;
  /** The objects, in the order the service gave them. */
  objects: SegmentObject[];
}

interface WireObject {
  label: string;
  frame: string;
  geometries: Geometry[];
  points: number;
  of: number;
  voxel_m: number;
}

/** Whether `buffer` is a segments message rather than a frame, picture or cloud. */
export function isSegments(buffer: ArrayBuffer): boolean {
  return (
    buffer.byteLength >= 4 && new DataView(buffer).getUint32(0, true) === MAGIC
  );
}

const utf8 = new TextDecoder();

export function decodeSegments(buffer: ArrayBuffer): Segments {
  if (buffer.byteLength < HEADER_LEN) {
    throw new Error(`segments too short: ${buffer.byteLength} bytes`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== MAGIC) {
    throw new Error(`not segments: magic 0x${magic.toString(16)}`);
  }
  const length = view.getUint32(16, true);
  if (HEADER_LEN + length > buffer.byteLength) {
    throw new Error("segments end inside their description");
  }
  const header = JSON.parse(
    utf8.decode(new Uint8Array(buffer, HEADER_LEN, length)),
  ) as { service: string; objects: WireObject[] };
  // The points start on the next four-byte boundary, so they can be viewed in place.
  let at = Math.ceil((HEADER_LEN + length) / 4) * 4;
  const objects = header.objects.map((o) => {
    if (at + o.points * 12 > buffer.byteLength) {
      throw new Error("segments end inside their points");
    }
    const positions = new Float32Array(buffer, at, o.points * 3);
    at += o.points * 12;
    return {
      label: o.label,
      frame: o.frame,
      geometries: o.geometries,
      count: o.points,
      of: o.of,
      voxelM: o.voxel_m,
      positions,
    };
  });
  return {
    requestId: view.getUint32(4, true),
    tNs: view.getBigInt64(8, true),
    service: header.service,
    objects,
  };
}
