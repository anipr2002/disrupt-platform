/**
 * The rules of a dashboard's layout: a tree whose inner nodes split their room in a row
 * or a column, in shares, and whose leaves are stacks of panels shown as tabs.
 *
 * Every function here takes a tree and returns a new one, so the rules can be tested on
 * their own and React can tell when something changed. The shape is the one the engine
 * keeps (`crates/dashboards`), which checks it again on every write; the limits below
 * are its limits, so nothing made here is refused there.
 *
 * Panels are found by their id, never by where they are: a drag, a key and an agent all
 * name a panel, and the tree finds its stack.
 */

/** What a panel shows. */
export type Panel =
  | { kind: "scene"; id: string }
  | { kind: "plot"; id: string; signals: string[] }
  | { kind: "camera"; id: string; camera: string }
  | { kind: "control"; id: string; component: string }
  | { kind: "log"; id: string }
  | { kind: "readings"; id: string; signals: string[] }
  | { kind: "raw_messages"; id: string; topic: string };

export type PanelKind = Panel["kind"];

export const PANEL_KINDS: readonly PanelKind[] = [
  "scene",
  "plot",
  "camera",
  "control",
  "log",
  "readings",
];

/** Which way a split shares its room: side by side, or one above another. */
export type Direction = "row" | "column";

export interface Split {
  kind: "split";
  direction: Direction;
  children: Node[];
  /** Each child's share, adding up to 1. */
  sizes: number[];
}

export interface Tabs {
  kind: "tabs";
  panels: Panel[];
  /** The index of the panel shown. */
  active: number;
}

export type Node = Split | Tabs;

export interface Dashboard {
  id: string;
  name: string;
  /** Null for a dashboard with no panels yet. */
  layout: Node | null;
}

/** Where on a panel something is dropped: one of its edges, or its middle. */
export type Zone = "left" | "right" | "top" | "bottom" | "center";

/** The way a key moves from one panel to the next. */
export type Way = "left" | "right" | "up" | "down";

/** Where a node sits in the tree: the index of each child taken from the root. */
export type Path = readonly number[];

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The most panels a dashboard holds. */
export const MOST_PANELS = 32;
/** How deep the tree may go, a stack of tabs counting as one level. */
export const DEEPEST = 8;
/** The most signals a plot or a list of readings shows. */
export const MOST_SIGNALS = 8;
/** The longest name a dashboard may have. */
export const LONGEST_NAME = 64;

const ID = /^[A-Za-z0-9_-]{1,64}$/;

// ── Reading the tree ────────────────────────────────────────────────────────────────

/** Every panel, left to right and top to bottom. */
export function panelsOf(node: Node | null): Panel[] {
  if (!node) return [];
  return node.kind === "tabs"
    ? node.panels
    : node.children.flatMap((child) => panelsOf(child));
}

/** The panel with `id`, if the tree has it. */
export function findPanel(node: Node | null, id: string): Panel | undefined {
  return panelsOf(node).find((panel) => panel.id === id);
}

/** The path to the stack that holds `id`, or null. */
export function stackPath(node: Node | null, id: string): number[] | null {
  if (!node) return null;
  if (node.kind === "tabs") {
    return node.panels.some((panel) => panel.id === id) ? [] : null;
  }
  for (let i = 0; i < node.children.length; i++) {
    const below = stackPath(node.children[i], id);
    if (below) return [i, ...below];
  }
  return null;
}

/** The node at `path`. */
export function nodeAt(node: Node, path: Path): Node | undefined {
  let here: Node | undefined = node;
  for (const index of path) {
    if (here?.kind !== "split") return undefined;
    here = here.children[index];
  }
  return here;
}

/** How many levels the tree has, a stack of tabs counting as one. */
export function depthOf(node: Node | null): number {
  if (!node) return 0;
  return node.kind === "tabs"
    ? 1
    : 1 + Math.max(...node.children.map((child) => depthOf(child)));
}

/** The panels shown: each stack's active one. */
export function shownPanels(node: Node | null): Panel[] {
  if (!node) return [];
  return node.kind === "tabs"
    ? [node.panels[node.active]].filter(Boolean)
    : node.children.flatMap((child) => shownPanels(child));
}

// ── Changing the tree ───────────────────────────────────────────────────────────────

/** `node` with the node at `path` replaced by what `change` makes of it. */
function replaceAt(
  node: Node,
  path: Path,
  change: (found: Node) => Node | null,
): Node | null {
  if (path.length === 0) return change(node);
  if (node.kind !== "split") return node;
  const [index, ...rest] = path;
  const child = node.children[index];
  if (!child) return node;
  const changed = replaceAt(child, rest, change);
  const children = [...node.children];
  const sizes = [...node.sizes];
  if (changed === null) {
    children.splice(index, 1);
    sizes.splice(index, 1);
  } else {
    children[index] = changed;
  }
  return tidy({ ...node, children, sizes });
}

/**
 * Shares that add up to 1, in proportion to `sizes`. One that is not a number above 0
 * is given the mean of the others; when none is, all are equal.
 */
export function normalised(sizes: readonly number[]): number[] {
  const good = sizes.filter((s) => Number.isFinite(s) && s > 0);
  if (good.length === 0) return sizes.map(() => 1 / sizes.length);
  const mean = good.reduce((a, b) => a + b, 0) / good.length;
  const usable = sizes.map((s) => (Number.isFinite(s) && s > 0 ? s : mean));
  const total = usable.reduce((a, b) => a + b, 0);
  return usable.map((s) => s / total);
}

/**
 * A split as the engine keeps one: no split of one child (the child takes its place),
 * no split of none, no split inside one of the same direction (its children join the
 * outer one in their shares), and shares that add up to 1.
 */
function tidy(split: Split): Node | null {
  if (split.children.length === 0) return null;
  if (split.children.length === 1) return split.children[0];
  const children: Node[] = [];
  const sizes: number[] = [];
  const shares = normalised(split.sizes);
  split.children.forEach((child, i) => {
    if (child.kind === "split" && child.direction === split.direction) {
      const inner = normalised(child.sizes);
      child.children.forEach((grandchild, j) => {
        children.push(grandchild);
        sizes.push(shares[i] * inner[j]);
      });
    } else {
      children.push(child);
      sizes.push(shares[i]);
    }
  });
  return { ...split, children, sizes: normalised(sizes) };
}

/** Takes the panel `id` out. A stack left empty goes, and a split left with one child. */
export function removePanel(node: Node | null, id: string): Node | null {
  if (!node) return null;
  const path = stackPath(node, id);
  if (!path) return node;
  return replaceAt(node, path, (stack) => {
    if (stack.kind !== "tabs") return stack;
    const index = stack.panels.findIndex((panel) => panel.id === id);
    const panels = stack.panels.filter((panel) => panel.id !== id);
    if (panels.length === 0) return null;
    // The tab beside the one closed is shown, as a browser does.
    const active =
      stack.active > index || stack.active === panels.length
        ? Math.max(stack.active - 1, 0)
        : stack.active;
    return { ...stack, panels, active };
  });
}

const AXIS: Record<Exclude<Zone, "center">, Direction> = {
  left: "row",
  right: "row",
  top: "column",
  bottom: "column",
};

const BEFORE: Record<Exclude<Zone, "center">, boolean> = {
  left: true,
  right: false,
  top: true,
  bottom: false,
};

/**
 * Puts `panel` beside the stack holding `target`: in it as the tab shown, for the
 * middle, or in a stack of its own on that edge, taking half the target's room. A
 * split along the same line takes it as one more child, so splitting the same way
 * twice gives three side by side rather than a split inside a split.
 *
 * An edge that would make the tree deeper than the engine keeps puts it in the stack
 * instead, so nothing made here is refused there.
 */
export function insertPanel(
  node: Node | null,
  panel: Panel,
  target: string | null,
  zone: Zone,
): Node {
  const alone: Tabs = { kind: "tabs", panels: [panel], active: 0 };
  if (!node) return alone;
  const path = target === null ? null : stackPath(node, target);
  if (!path) {
    // Nowhere named: beside everything, at the right.
    return tidy({
      kind: "split",
      direction: "row",
      children: [node, alone],
      sizes: [0.5, 0.5],
    }) as Node;
  }
  if (zone === "center") return intoStack(node, path, panel);

  const direction = AXIS[zone];
  const before = BEFORE[zone];
  const parentPath = path.slice(0, -1);
  const parent = path.length > 0 ? nodeAt(node, parentPath) : undefined;
  let made: Node | null;
  if (parent?.kind === "split" && parent.direction === direction) {
    // One more child of the split already along this line.
    const index = path[path.length - 1];
    made = replaceAt(node, parentPath, (found) => {
      if (found.kind !== "split") return found;
      const children = [...found.children];
      const sizes = [...found.sizes];
      const half = sizes[index] / 2;
      sizes[index] = half;
      const at = before ? index : index + 1;
      children.splice(at, 0, alone);
      sizes.splice(at, 0, half);
      return { ...found, children, sizes };
    });
  } else {
    made = replaceAt(node, path, (stack) => ({
      kind: "split",
      direction,
      children: before ? [alone, stack] : [stack, alone],
      sizes: [0.5, 0.5],
    }));
  }
  if (!made || depthOf(made) > DEEPEST) return intoStack(node, path, panel);
  return made;
}

function intoStack(node: Node, path: Path, panel: Panel): Node {
  return (
    replaceAt(node, path, (stack) =>
      stack.kind === "tabs"
        ? {
            ...stack,
            panels: [...stack.panels, panel],
            active: stack.panels.length,
          }
        : stack,
    ) ?? node
  );
}

/**
 * Moves the panel `id` beside the stack holding `target`, as `insertPanel` puts one.
 * Dropped on its own stack's edge, it leaves the stack's other tabs for a stack of its
 * own there; dropped on its own stack's middle, or on the edge of a stack it is alone
 * in, nothing changes.
 */
export function movePanel(
  node: Node | null,
  id: string,
  target: string,
  zone: Zone,
): Node | null {
  if (!node) return node;
  const panel = findPanel(node, id);
  const from = stackPath(node, id);
  const to = stackPath(node, target);
  if (!panel || !from || !to) return node;
  let anchor = target;
  if (samePath(from, to)) {
    const stack = nodeAt(node, from);
    if (zone === "center" || stack?.kind !== "tabs" || stack.panels.length < 2)
      return node;
    // Its own stack, without it, is what it goes beside.
    anchor = stack.panels.find((p) => p.id !== id)?.id ?? target;
  }
  const without = removePanel(node, id);
  return insertPanel(without, panel, anchor, zone);
}

const samePath = (a: Path, b: Path) =>
  a.length === b.length && a.every((index, i) => index === b[i]);

/**
 * Adds `panel` beside `near`, splitting its stack along its longer side, or anywhere
 * when there is nothing near. Refused, giving back the same tree, once the dashboard
 * holds as many panels as it may.
 */
export function addPanel(
  node: Node | null,
  panel: Panel,
  near: string | null,
  zone: Zone,
): Node {
  if (panelsOf(node).length >= MOST_PANELS && node) return node;
  const target = near ?? panelsOf(node).at(-1)?.id ?? null;
  return insertPanel(node, panel, target, zone);
}

/** Shows the tab `id` in its stack. */
export function activate(node: Node | null, id: string): Node | null {
  if (!node) return node;
  const path = stackPath(node, id);
  if (!path) return node;
  return replaceAt(node, path, (stack) => {
    if (stack.kind !== "tabs") return stack;
    const active = stack.panels.findIndex((panel) => panel.id === id);
    return active === stack.active ? stack : { ...stack, active };
  });
}

/** Changes what the panel `id` shows, keeping where it is. */
export function changePanel(
  node: Node | null,
  id: string,
  change: (panel: Panel) => Panel,
): Node | null {
  if (!node) return node;
  const path = stackPath(node, id);
  if (!path) return node;
  return replaceAt(node, path, (stack) =>
    stack.kind === "tabs"
      ? {
          ...stack,
          panels: stack.panels.map((p) => (p.id === id ? change(p) : p)),
        }
      : stack,
  );
}

/** Sets the shares of the split at `path`. */
export function setSizes(node: Node, path: Path, sizes: number[]): Node {
  return (
    replaceAt(node, path, (split) =>
      split.kind === "split" && sizes.length === split.children.length
        ? { ...split, sizes: normalised(sizes) }
        : split,
    ) ?? node
  );
}

/** Gives every child of the split at `path` an equal share. */
export function evenSizes(node: Node, path: Path): Node {
  const split = nodeAt(node, path);
  if (split?.kind !== "split") return node;
  return setSizes(
    node,
    path,
    split.children.map(() => 1 / split.children.length),
  );
}

/**
 * The shares after the divider between child `index` and the next is moved by `by`, a
 * share of the whole split. Neither of the two it lies between goes below `least`; when
 * the two together have less than twice that, they keep their proportions. The others
 * do not change.
 */
export function dragDivider(
  sizes: readonly number[],
  index: number,
  by: number,
  least: number,
): number[] {
  const next = [...sizes];
  const a = sizes[index];
  const b = sizes[index + 1];
  if (a === undefined || b === undefined || !Number.isFinite(by)) return next;
  const pair = a + b;
  if (pair <= least * 2) return next;
  const moved = Math.min(Math.max(a + by, least), pair - least);
  next[index] = moved;
  next[index + 1] = pair - moved;
  return next;
}

// ── Where everything is ─────────────────────────────────────────────────────────────

/** One stack of tabs, where it is and what its body shows. */
export interface StackPlace {
  path: number[];
  /** The whole stack, its tab bar included. */
  rect: Rect;
  /** Under its tab bar: where its panel is shown. */
  body: Rect;
  panels: Panel[];
  active: number;
}

/** One divider between two children of a split. */
export interface DividerPlace {
  path: number[];
  /** The child before it. */
  index: number;
  direction: Direction;
  /** The hairline itself, one pixel across. */
  rect: Rect;
  /** The whole split, to turn a pointer's travel into a share of it. */
  span: Rect;
}

export interface Placed {
  stacks: StackPlace[];
  dividers: DividerPlace[];
  /** Where each panel shown is drawn, by id. Panels in hidden tabs have none. */
  panels: Map<string, Rect>;
}

export interface Room {
  /** Height of each stack's tab bar. */
  tabBar: number;
  /** Width of each divider. */
  divider: number;
}

/**
 * Where every stack, divider and shown panel sits in `box`. Edges are rounded on their
 * own, so neighbours meet exactly with no gap and no overlap, and every pixel goes to a
 * panel or a divider. With `maximised`, its stack takes the whole box and nothing else
 * is placed.
 */
export function place(
  node: Node | null,
  box: Rect,
  room: Room,
  maximised: string | null = null,
): Placed {
  const placed: Placed = { stacks: [], dividers: [], panels: new Map() };
  if (!node) return placed;
  if (maximised) {
    const path = stackPath(node, maximised);
    const stack = path ? nodeAt(node, path) : undefined;
    if (path && stack?.kind === "tabs") {
      placeStack(stack, path, box, room, placed);
      return placed;
    }
  }
  placeNode(node, [], box, room, placed);
  return placed;
}

function placeStack(
  stack: Tabs,
  path: number[],
  rect: Rect,
  room: Room,
  placed: Placed,
) {
  const bar = Math.min(room.tabBar, rect.height);
  const body = {
    x: rect.x,
    y: rect.y + bar,
    width: rect.width,
    height: Math.max(rect.height - bar, 0),
  };
  placed.stacks.push({
    path,
    rect,
    body,
    panels: stack.panels,
    active: stack.active,
  });
  const shown = stack.panels[stack.active];
  if (shown) placed.panels.set(shown.id, body);
}

function placeNode(
  node: Node,
  path: number[],
  rect: Rect,
  room: Room,
  placed: Placed,
) {
  if (node.kind === "tabs") {
    placeStack(node, path, rect, room, placed);
    return;
  }
  const across = node.direction === "row";
  const start = across ? rect.x : rect.y;
  const length = across ? rect.width : rect.height;
  const gaps = room.divider * (node.children.length - 1);
  const usable = Math.max(length - gaps, 0);
  const shares = normalised(node.sizes);
  let taken = 0;
  let edge = start;
  node.children.forEach((child, i) => {
    taken += shares[i];
    const end =
      i === node.children.length - 1
        ? start + length
        : Math.round(start + usable * taken + room.divider * i);
    const size = Math.max(end - edge, 0);
    const childRect = across
      ? { x: edge, y: rect.y, width: size, height: rect.height }
      : { x: rect.x, y: edge, width: rect.width, height: size };
    placeNode(child, [...path, i], childRect, room, placed);
    if (i < node.children.length - 1) {
      placed.dividers.push({
        path,
        index: i,
        direction: node.direction,
        rect: across
          ? { x: end, y: rect.y, width: room.divider, height: rect.height }
          : { x: rect.x, y: end, width: rect.width, height: room.divider },
        span: rect,
      });
    }
    edge = end + room.divider;
  });
}

/**
 * Where on `rect` a drop at `point` lands: an edge when the point is within a quarter
 * of the rect's width or height of it (the nearest, if two), else the middle.
 */
export function dropZone(rect: Rect, point: { x: number; y: number }): Zone {
  const fx = (point.x - rect.x) / Math.max(rect.width, 1);
  const fy = (point.y - rect.y) / Math.max(rect.height, 1);
  const edges: [Zone, number][] = [
    ["left", fx],
    ["right", 1 - fx],
    ["top", fy],
    ["bottom", 1 - fy],
  ];
  let best: Zone = "center";
  let nearest = 0.25;
  for (const [zone, distance] of edges) {
    if (distance < nearest) {
      nearest = distance;
      best = zone;
    }
  }
  return best;
}

/** The part of `rect` a drop in `zone` would give the panel: half of it, or all. */
export function zoneRect(rect: Rect, zone: Zone): Rect {
  const halfW = Math.round(rect.width / 2);
  const halfH = Math.round(rect.height / 2);
  switch (zone) {
    case "left":
      return { ...rect, width: halfW };
    case "right":
      return { ...rect, x: rect.x + rect.width - halfW, width: halfW };
    case "top":
      return { ...rect, height: halfH };
    case "bottom":
      return { ...rect, y: rect.y + rect.height - halfH, height: halfH };
    case "center":
      return rect;
  }
}

/**
 * The panel a key moving `way` from `from` goes to: of those whose rect lies that way,
 * the one whose facing edge is nearest; of those equally near, the one sharing most of
 * the side it is reached across; then the one least far to the side; then the first
 * in reading order.
 */
export function neighbour(
  rects: ReadonlyMap<string, Rect>,
  from: string,
  way: Way,
): string | null {
  const here = rects.get(from);
  if (!here) return null;
  const across = way === "left" || way === "right";
  let best: string | null = null;
  let bestScore: [number, number, number] | null = null;
  for (const [id, rect] of rects) {
    if (id === from) continue;
    const gap =
      way === "left"
        ? here.x - (rect.x + rect.width)
        : way === "right"
          ? rect.x - (here.x + here.width)
          : way === "up"
            ? here.y - (rect.y + rect.height)
            : rect.y - (here.y + here.height);
    if (gap < -1) continue;
    const overlap = across
      ? Math.min(rect.y + rect.height, here.y + here.height) -
        Math.max(rect.y, here.y)
      : Math.min(rect.x + rect.width, here.x + here.width) -
        Math.max(rect.x, here.x);
    const sideways = across
      ? Math.abs(rect.y + rect.height / 2 - (here.y + here.height / 2))
      : Math.abs(rect.x + rect.width / 2 - (here.x + here.width / 2));
    // Within a few pixels counts as equal, so the first in reading order wins a tie.
    const score: [number, number, number] = [
      Math.round(Math.max(gap, 0) / 4),
      -Math.round(Math.max(overlap, 0) / 4),
      Math.round(sideways / 4),
    ];
    if (
      !bestScore ||
      score[0] < bestScore[0] ||
      (score[0] === bestScore[0] &&
        (score[1] < bestScore[1] ||
          (score[1] === bestScore[1] && score[2] < bestScore[2])))
    ) {
      bestScore = score;
      best = id;
    }
  }
  return best;
}

/** The edge a key moving `way` puts a panel on. */
export const ZONE_OF_WAY: Record<Way, Exclude<Zone, "center">> = {
  left: "left",
  right: "right",
  up: "top",
  down: "bottom",
};

/** The edge across from `zone`: moving a panel right puts it on its neighbour's left. */
export const FACING: Record<
  Exclude<Zone, "center">,
  Exclude<Zone, "center">
> = {
  left: "right",
  right: "left",
  top: "bottom",
  bottom: "top",
};

// ── Reading what was kept ───────────────────────────────────────────────────────────

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const names = (value: unknown): string[] =>
  Array.isArray(value)
    ? value
        .filter((v): v is string => typeof v === "string" && v.trim() !== "")
        .slice(0, MOST_SIGNALS)
    : [];

/** A panel from what was kept, or null for one this app cannot show. */
function readPanel(value: unknown, ids: Set<string>): Panel | null {
  if (!isObject(value) || typeof value.id !== "string" || !ID.test(value.id))
    return null;
  if (ids.has(value.id) || ids.size >= MOST_PANELS) return null;
  const id = value.id;
  let panel: Panel | null = null;
  switch (value.kind) {
    case "scene":
      panel = { kind: "scene", id };
      break;
    case "log":
      panel = { kind: "log", id };
      break;
    case "plot":
      panel = { kind: "plot", id, signals: names(value.signals) };
      break;
    case "readings":
      panel = { kind: "readings", id, signals: names(value.signals) };
      break;
    case "camera":
      if (typeof value.camera === "string" && value.camera.trim())
        panel = { kind: "camera", id, camera: value.camera };
      break;
    case "control":
      if (typeof value.component === "string" && value.component.trim())
        panel = { kind: "control", id, component: value.component };
      break;
    case "raw_messages":
      if (typeof value.topic === "string" && value.topic.trim())
        panel = { kind: "raw_messages", id, topic: value.topic };
      break;
  }
  if (panel) ids.add(id);
  return panel;
}

function readNode(
  value: unknown,
  depth: number,
  ids: Set<string>,
): Node | null {
  if (!isObject(value) || depth > DEEPEST) return null;
  if (value.kind === "tabs") {
    const panels = (Array.isArray(value.panels) ? value.panels : [])
      .map((p) => readPanel(p, ids))
      .filter((p): p is Panel => p !== null);
    if (panels.length === 0) return null;
    const active =
      typeof value.active === "number" && Number.isInteger(value.active)
        ? Math.min(Math.max(value.active, 0), panels.length - 1)
        : 0;
    return { kind: "tabs", panels, active };
  }
  if (value.kind === "split") {
    const direction: Direction =
      value.direction === "column" ? "column" : "row";
    const given = Array.isArray(value.children) ? value.children : [];
    const sizes = Array.isArray(value.sizes) ? value.sizes : [];
    const children: Node[] = [];
    const kept: number[] = [];
    given.forEach((child, i) => {
      const read = readNode(child, depth + 1, ids);
      if (!read) return;
      children.push(read);
      const size = sizes[i];
      kept.push(typeof size === "number" ? size : Number.NaN);
    });
    // A share that is missing or not a number becomes an equal one.
    const fair = 1 / Math.max(children.length, 1);
    return tidy({
      kind: "split",
      direction,
      children,
      sizes: kept.map((s) => (Number.isFinite(s) && s > 0 ? s : fair)),
    });
  }
  return null;
}

/**
 * A dashboard from what was kept or written by hand, or null if it is not one. Kinder
 * than the engine's check, since what it reads may be older than this app or written
 * by an agent: a panel this app cannot show is left out, a stack or split left empty
 * goes, missing shares become equal ones, a nested split along the same line joins its
 * parent, and a name too long is cut.
 */
export function loadDashboard(value: unknown): Dashboard | null {
  if (!isObject(value) || typeof value.id !== "string" || !ID.test(value.id))
    return null;
  const name =
    typeof value.name === "string" && value.name.trim()
      ? value.name.trim().slice(0, LONGEST_NAME)
      : "Dashboard";
  return {
    id: value.id,
    name,
    layout: readNode(value.layout, 1, new Set()),
  };
}

/** A dashboard as the engine takes it. */
export function serializeDashboard(dashboard: Dashboard): string {
  return JSON.stringify(dashboard);
}
