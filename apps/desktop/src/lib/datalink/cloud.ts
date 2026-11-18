/**
 * Decoder for the binary message that carries one point cloud, thinned for a view.
 *
 * The layout is defined in `crates/datalink/src/cloud.rs`; the two must change
 * together. A cloud is told apart from a frame or a picture by its first four bytes.
 */

const MAGIC = 0x314c4344; // "DCL1"
const HEADER_LEN = 32;
const COLOURED = 1;

/** A camera's point cloud, as thinned for the view that asked for it. */
export interface PointCloud {
  requestId: number;
  /** When it was taken, nanoseconds since the Unix epoch, by this computer's clock. */
  tNs: bigint;
  /** How many points are here. */
  count: number;
  /** How many points the cloud had before it was thinned. */
  of: number;
  /** The edge of the voxels each point stands for, in metres; 0 when none was left out. */
  voxelM: number;
  /** x, y and z of each point in metres, a view onto the received message. */
  positions: Float32Array;
  /** Red, green and blue of each point, a view onto the message, or null. */
  colours: Uint8Array | null;
}

/** Whether `buffer` is a point cloud message rather than a frame or a picture. */
export function isCloud(buffer: ArrayBuffer): boolean {
  return (
    buffer.byteLength >= 4 && new DataView(buffer).getUint32(0, true) === MAGIC
  );
}

export function decodeCloud(buffer: ArrayBuffer): PointCloud {
  if (buffer.byteLength < HEADER_LEN) {
    throw new Error(`point cloud too short: ${buffer.byteLength} bytes`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== MAGIC) {
    throw new Error(`not a point cloud: magic 0x${magic.toString(16)}`);
  }
  const count = view.getUint32(16, true);
  const coloured = (view.getUint32(28, true) & COLOURED) !== 0;
  const colourAt = HEADER_LEN + count * 12;
  if (colourAt + (coloured ? count * 3 : 0) > buffer.byteLength) {
    throw new Error("point cloud ends inside its points");
  }
  return {
    requestId: view.getUint32(4, true),
    tNs: view.getBigInt64(8, true),
    count,
    of: view.getUint32(20, true),
    voxelM: view.getFloat32(24, true),
    positions: new Float32Array(buffer, HEADER_LEN, count * 3),
    colours: coloured ? new Uint8Array(buffer, colourAt, count * 3) : null,
  };
}
