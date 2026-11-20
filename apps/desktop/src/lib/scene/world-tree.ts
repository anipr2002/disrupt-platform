/**
 * The World tree down the left of the Scene: every frame nested under its parent, each
 * part's shapes under its frame, then a section for each layer that shows things
 * (obstacles, what programs draw, point clouds, the plan), and the rules for moving
 * through it with the keyboard and hiding parts of it.
 *
 * Every entry has an id that is also how the view knows it, so selecting in the tree
 * selects in the view and the reverse. Kept free of React and three.js so the rules
 * can be tested on their own.
 */

import type { PlacedGeometry, PlacedScene, Shape } from "./frame-system";
import { WORLD } from "./frame-system";

/** The id of the frame called `name`. */
export const frameId = (name: string) => `f:${name}`;
/** The id of a layer's section of the tree. */
export const layerId = (layer: string) => `l:${layer}`;
/** The id of one thing a layer shows. */
export const entryId = (layer: string, entry: string) => `e:${layer}/${entry}`;
/** The id of a heading within a layer's section, such as a store or a camera. */
export const groupId = (layer: string, group: string) => `g:${layer}/${group}`;
/**
 * The id of one shape of a frame: its frame, the link of the frame's model it belongs
 * to (empty for the frame's own shape), and which of that link's shapes it is.
 */
export const shapeId = (frame: string, link: string | null, index: number) =>
  `s:${frame}|${link ?? ""}|${index}`;

/** What an id names, read back. */
export type Named =
  | { kind: "frame"; frame: string }
  | { kind: "shape"; frame: string; link: string | null; index: number }
  | { kind: "layer"; layer: string }
  | { kind: "group"; layer: string; group: string }
  | { kind: "entry"; layer: string; entry: string };

/** What `id` names, or null for something that is not an id of the tree. */
export function parseId(id: string): Named | null {
  const body = id.slice(2);
  switch (id.slice(0, 2)) {
    case "f:":
      return { kind: "frame", frame: body };
    case "l:":
      return { kind: "layer", layer: body };
    case "e:":
    case "g:": {
      const slash = body.indexOf("/");
      if (slash < 0) return null;
      const layer = body.slice(0, slash);
      const rest = body.slice(slash + 1);
      return id.startsWith("e:")
        ? { kind: "entry", layer, entry: rest }
        : { kind: "group", layer, group: rest };
    }
    case "s:": {
      // A frame's name may hold anything but the two bars split off from its end.
      const last = body.lastIndexOf("|");
      const middle = body.lastIndexOf("|", last - 1);
      if (middle < 0) return null;
      const index = Number(body.slice(last + 1));
      if (!Number.isInteger(index)) return null;
      const link = body.slice(middle + 1, last);
      return {
        kind: "shape",
        frame: body.slice(0, middle),
        link: link === "" ? null : link,
        index,
      };
    }
    default:
      return null;
  }
}

/**
 * Each shape's id, in the order of `geometries`: shapes of the same frame and link are
 * numbered in the order they come, as `placeScene` gives them every time.
 */
export function geometryIds(geometries: readonly PlacedGeometry[]): string[] {
  const counts = new Map<string, number>();
  return geometries.map((g) => {
    const base = `${g.frame}|${g.link ?? ""}`;
    const index = counts.get(base) ?? 0;
    counts.set(base, index + 1);
    return shapeId(g.frame, g.link, index);
  });
}

/** One thing a layer shows, as the tree lists it. */
export interface ListedEntry {
  /** Unique within its layer. */
  id: string;
  name: string;
  /** A word for what it is, such as "obstacle" or "cloud". */
  kind: string;
  /** A heading to list it under within its layer, such as its store; none lists it straight under the layer. */
  group?: string | null;
}

/** A layer's section of the tree. */
export interface ListedLayer {
  id: string;
  title: string;
  entries: readonly ListedEntry[];
}

/** One entry of the tree. */
export interface TreeNode {
  id: string;
  name: string;
  /** A word for what it is, shown after the name, quieter. */
  kind: string;
  /** The entry it is listed under, or null at the top. */
  parent: string | null;
  /** How far in it is listed, 0 at the top. */
  depth: number;
  /** Whether anything is listed under it. */
  children: boolean;
}

/** What a shape is called in the tree: its label, else its link, else its kind. */
function shapeName(g: PlacedGeometry): string {
  return g.label || g.link || g.shape.kind;
}

/** The word for a kind of shape. */
export function shapeKind(shape: Shape): string {
  return shape.kind === "points" ? "points" : shape.kind;
}

/**
 * The whole tree, in the order it is listed: the world, every frame under its parent
 * by name, a frame's model's shapes under it before the frames hanging from it, then
 * each layer that shows something, with its things under it. A frame whose only shape
 * is its own lists it on its own row, as the frame's kind, rather than under it.
 */
export function worldTree(
  scene: PlacedScene | null,
  layers: readonly ListedLayer[],
): TreeNode[] {
  const nodes: TreeNode[] = [];
  const frames = scene?.frames ?? [];
  const geometries = scene?.geometries ?? [];
  const ids = geometryIds(geometries);
  const childFrames = new Map<string, string[]>();
  for (const frame of frames) {
    const list = childFrames.get(frame.parent) ?? [];
    list.push(frame.name);
    childFrames.set(frame.parent, list);
  }
  for (const list of childFrames.values())
    list.sort((a, b) => a.localeCompare(b));
  const shapesOf = new Map<string, Array<{ id: string; g: PlacedGeometry }>>();
  geometries.forEach((g, i) => {
    const list = shapesOf.get(g.frame) ?? [];
    list.push({ id: ids[i], g });
    shapesOf.set(g.frame, list);
  });

  const visit = (name: string, parent: string | null, depth: number) => {
    const shapes = shapesOf.get(name) ?? [];
    const own = shapes.length === 1 && shapes[0].g.link === null;
    const listedShapes = own ? [] : shapes;
    const kids = childFrames.get(name) ?? [];
    const id = frameId(name);
    nodes.push({
      id,
      name,
      kind: own ? shapeKind(shapes[0].g.shape) : name === WORLD ? "" : "frame",
      parent,
      depth,
      children: listedShapes.length + kids.length > 0,
    });
    for (const { id: shape, g } of listedShapes) {
      nodes.push({
        id: shape,
        name: shapeName(g),
        kind: shapeKind(g.shape),
        parent: id,
        depth: depth + 1,
        children: false,
      });
    }
    for (const kid of kids) visit(kid, id, depth + 1);
  };
  visit(WORLD, null, 0);

  for (const layer of layers) {
    if (layer.entries.length === 0) continue;
    const id = layerId(layer.id);
    nodes.push({
      id,
      name: layer.title,
      kind: "",
      parent: null,
      depth: 0,
      children: true,
    });
    // Grouped things under their heading, the headings in the order first met, and
    // things with no group after the layer's title, before any heading.
    const groups: string[] = [];
    for (const entry of layer.entries) {
      if (entry.group && !groups.includes(entry.group))
        groups.push(entry.group);
    }
    const thing = (entry: ListedEntry, parent: string, depth: number) =>
      nodes.push({
        id: entryId(layer.id, entry.id),
        name: entry.name,
        kind: entry.kind,
        parent,
        depth,
        children: false,
      });
    for (const entry of layer.entries) if (!entry.group) thing(entry, id, 1);
    for (const group of groups) {
      const heading = groupId(layer.id, group);
      nodes.push({
        id: heading,
        name: group,
        kind: "",
        parent: id,
        depth: 1,
        children: true,
      });
      for (const entry of layer.entries)
        if (entry.group === group) thing(entry, heading, 2);
    }
  }
  return nodes;
}

/** The entries shown, given those whose children are folded away. */
export function shownRows(
  nodes: readonly TreeNode[],
  folded: ReadonlySet<string>,
): TreeNode[] {
  const rows: TreeNode[] = [];
  const hiddenUnder = new Set<string>();
  for (const node of nodes) {
    if (node.parent !== null && hiddenUnder.has(node.parent)) {
      hiddenUnder.add(node.id);
      continue;
    }
    rows.push(node);
    if (folded.has(node.id)) hiddenUnder.add(node.id);
  }
  return rows;
}

/**
 * Whether `id` is hidden from the view: hidden itself, or listed under something
 * hidden. A frame hidden takes its shapes and the frames hanging from it with it.
 */
export function isHidden(
  id: string,
  nodes: ReadonlyMap<string, TreeNode>,
  hidden: ReadonlySet<string>,
): boolean {
  let at: string | null = id;
  while (at !== null) {
    if (hidden.has(at)) return true;
    at = nodes.get(at)?.parent ?? null;
  }
  return false;
}

/** What a key does in the tree. */
export type TreeMove =
  | { kind: "select"; id: string }
  | { kind: "fold"; id: string }
  | { kind: "unfold"; id: string }
  | { kind: "hide"; id: string };

/**
 * What `key` does in the tree with `current` selected among the shown `rows`, or null
 * for a key it leaves alone. Up and down go to the row above and below, right unfolds
 * an entry or goes to its first child, left folds it or goes to its parent, Home and
 * End go to the first and last rows, and H hides or shows what is selected. With
 * nothing selected, any of the moves selects the first row.
 */
export function treeKey(
  rows: readonly TreeNode[],
  current: string | null,
  folded: ReadonlySet<string>,
  key: string,
): TreeMove | null {
  if (rows.length === 0) return null;
  const at = current === null ? -1 : rows.findIndex((r) => r.id === current);
  const select = (index: number): TreeMove => ({
    kind: "select",
    id: rows[Math.min(Math.max(index, 0), rows.length - 1)].id,
  });
  if (at < 0) {
    return ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Home"].includes(
      key,
    )
      ? select(0)
      : key === "End"
        ? select(rows.length - 1)
        : null;
  }
  const row = rows[at];
  switch (key) {
    case "ArrowDown":
      return select(at + 1);
    case "ArrowUp":
      return select(at - 1);
    case "Home":
      return select(0);
    case "End":
      return select(rows.length - 1);
    case "ArrowRight":
      if (!row.children) return null;
      if (folded.has(row.id)) return { kind: "unfold", id: row.id };
      return select(at + 1);
    case "ArrowLeft": {
      if (row.children && !folded.has(row.id))
        return { kind: "fold", id: row.id };
      if (row.parent === null) return null;
      return { kind: "select", id: row.parent };
    }
    case "h":
    case "H":
      return { kind: "hide", id: row.id };
    default:
      return null;
  }
}
