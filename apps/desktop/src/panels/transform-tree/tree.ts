/**
 * The rules of Transform Tree, free of React: the frames the `transform_tree` processor
 * sends, laid out as a tree, and a rotation as roll, pitch and yaw.
 */

/** One frame, as the processor sends it. */
export interface Frame {
  frame: string;
  parent: string | null;
  translation: [number, number, number] | null;
  rotation: [number, number, number, number] | null;
  stamp_ns: string | null;
  received_ns: string | null;
  topic: string | null;
  count: number;
}

/** Foxglove's Transform Tree keeps no settings of its own. */
export type TransformTreeConfig = Record<string, never>;

export const TF_SCHEMAS = [
  "tf2_msgs/msg/TFMessage",
  "tf2_msgs/TFMessage",
  "foxglove.FrameTransform",
  "foxglove.FrameTransforms",
  "foxglove_msgs/msg/FrameTransform",
  "foxglove_msgs/msg/FrameTransforms",
];

/** A frame with how deep it is, in the order the tree shows them. */
export interface Placed {
  frame: Frame;
  depth: number;
}

/** Every frame under its parent, roots first, each level by name. */
export function treeOf(frames: readonly Frame[]): Placed[] {
  const children = new Map<string, Frame[]>();
  const known = new Set(frames.map((f) => f.frame));
  const roots: Frame[] = [];
  for (const frame of frames) {
    if (frame.parent === null || !known.has(frame.parent)) roots.push(frame);
    else {
      const siblings = children.get(frame.parent) ?? [];
      siblings.push(frame);
      children.set(frame.parent, siblings);
    }
  }
  const placed: Placed[] = [];
  const seen = new Set<string>();
  const visit = (frame: Frame, depth: number) => {
    // A cycle in what the source sent must not loop forever.
    if (seen.has(frame.frame)) return;
    seen.add(frame.frame);
    placed.push({ frame, depth });
    for (const child of (children.get(frame.frame) ?? []).sort((a, b) =>
      a.frame.localeCompare(b.frame),
    ))
      visit(child, depth + 1);
  };
  for (const root of roots.sort((a, b) => a.frame.localeCompare(b.frame)))
    visit(root, 0);
  // Frames only in a cycle have no root; show them too.
  for (const frame of frames) if (!seen.has(frame.frame)) visit(frame, 0);
  return placed;
}

/** A quaternion as roll, pitch and yaw, in degrees. */
export function rpyDegrees([x, y, z, w]: [number, number, number, number]): [
  number,
  number,
  number,
] {
  const roll = Math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y));
  const sinPitch = Math.max(-1, Math.min(1, 2 * (w * y - z * x)));
  const pitch = Math.asin(sinPitch);
  const yaw = Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z));
  const deg = 180 / Math.PI;
  return [roll * deg, pitch * deg, yaw * deg];
}
