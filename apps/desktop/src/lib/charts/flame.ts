/**
 * Lays out a flame graph: where each frame of a sampled call tree goes.
 *
 * Each row is one level of calls, the root at the top. A frame's width is its share
 * of all samples, counting the samples spent in everything it called, and the frames
 * it called sit side by side underneath it, in the order given.
 */

/** One function in a call tree, with the samples taken while it alone was running. */
export interface FrameNode {
  name: string;
  self: number;
  children: FrameNode[];
}

/** Where one frame is drawn. Positions are shares of the full width, 0 to 1. */
export interface FlameBlock {
  /** Unique within one layout: the frame's path from the root, by position and name. */
  id: string;
  parentId: string | null;
  name: string;
  /** The names of the calls from the root down to this one, the root's own excluded. */
  path: string[];
  depth: number;
  x0: number;
  x1: number;
  /** Samples in this frame and everything it called. */
  value: number;
}

/** Samples in a call and everything it called. */
export function totalSamples(node: FrameNode): number {
  return node.children.reduce(
    (sum, child) => sum + totalSamples(child),
    node.self,
  );
}

const total = totalSamples;

/**
 * The call a path of names leads to from `root`, for zooming into part of a flame
 * graph. A zoom is kept as names rather than as a node, so it survives new data;
 * when part of the path is no longer there, it stops at the deepest call that is,
 * and says which path it actually followed.
 */
export function focusOn(
  root: FrameNode,
  path: readonly string[],
): { node: FrameNode; path: string[] } {
  let node = root;
  const followed: string[] = [];
  for (const name of path) {
    const next = node.children.find((child) => child.name === name);
    if (!next) break;
    node = next;
    followed.push(name);
  }
  return { node, path: followed };
}

/**
 * Every frame worth drawing. Frames narrower than `minWidth` are left out with
 * everything under them: drawing thousands of invisible slivers costs time and
 * shows nothing.
 */
export function flameLayout(
  root: FrameNode,
  { minWidth = 0 }: { minWidth?: number } = {},
): FlameBlock[] {
  const all = total(root);
  if (all <= 0) return [];

  const blocks: FlameBlock[] = [];
  const place = (
    node: FrameNode,
    value: number,
    x0: number,
    depth: number,
    parentId: string | null,
    index: number,
    path: string[],
  ) => {
    const width = value / all;
    if (width < minWidth) return;
    const id =
      parentId === null ? node.name : `${parentId}/${index}:${node.name}`;
    blocks.push({
      id,
      parentId,
      name: node.name,
      path,
      depth,
      x0,
      x1: x0 + width,
      value,
    });
    let at = x0;
    for (const [i, child] of node.children.entries()) {
      const childValue = total(child);
      place(child, childValue, at, depth + 1, id, i, [...path, child.name]);
      at += childValue / all;
    }
  };
  place(root, all, 0, 0, null, 0, []);
  return blocks;
}
