/**
 * The rules of a dashboard's layout: a tree whose inner nodes split their room in a row
 * or a column, in shares, and whose leaves are stacks of panels shown as tabs. A Tab
 * panel (Foxglove's) is a panel whose named tabs each hold a tree of their own, so the
 * rules below reach into them too: a panel can be moved into a Tab panel's tab, out of
 * it, or from one tab to another, and the Tab panel moves with everything it holds.
 *
 * Every function here takes a tree and returns a new one, so the rules can be tested on
 * their own and React can tell when something changed. The shape is the one the engine
 * keeps (`crates/dashboards`), which checks it again on every write; the limits below
 * are its limits, so nothing made here is refused there.
 *
 * Panels are found by their id, never by where they are: a drag, a key and an agent all
 * name a panel, and the tree finds its stack.
 */

import { readVariables } from "./variables";

/** A panel's settings, as Foxglove keeps them for its type: any JSON object. */
export type Config = Record<string, unknown>;

/**
 * Any panel of the registry (`src/panels/`), by the type Foxglove gives it (`"Image"`,
 * `"3D"`, `"Markdown"`, …), with Foxglove's settings for that type. One whose type the
 * app does not draw yet keeps its tile and settings.
 */
export interface GenericPanel {
  kind: "panel";
  id: string;
  type: string;
  config: Config;
}

/** One tab of a Tab panel: its title and what it holds. */
export interface Page {
  title: string;
  /** Null for a tab with nothing in it yet. */
  layout: Node | null;
}

/** Foxglove's Tab panel: named tabs, each holding an arrangement of its own. */
export interface TabPanel {
  kind: "tab";
  id: string;
  tabs: Page[];
  /** The tab shown; 0 when it has none. */
  active: number;
}

/** What a panel shows. */
export type Panel =
  | { kind: "scene"; id: string }
  | { kind: "plot"; id: string; signals: string[] }
  | { kind: "camera"; id: string; camera: string }
  | { kind: "control"; id: string; component: string }
  | { kind: "log"; id: string }
  | { kind: "readings"; id: string; signals: string[] }
  | { kind: "raw_messages"; id: string; topic: string }
  | GenericPanel
  | TabPanel;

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
  /**
   * Its variables, by name, as Foxglove keeps a layout's (`variables.ts`); left out
   * when it has none.
   */
  globalVariables?: Record<string, unknown>;
  /**
   * Its user scripts, by id, as Foxglove keeps a layout's (`userNodes`): TypeScript that
   * turns input topics into an output topic (`src/lib/user-scripts/`); left out when it
   * has none.
   */
  userNodes?: Record<string, UserNode>;
}

/**
 * A user script as a layout keeps it. Whatever else Foxglove wrote beside its name and
 * code is kept as it was, though not named here.
 */
export interface UserNode {
  name: string;
  sourceCode: string;
}

/** The user scripts in `value` that have a name and code, in their order. */
export function readUserNodes(value: unknown): Record<string, UserNode> {
  if (!isObject(value)) return {};
  const out: Record<string, UserNode> = {};
  for (const [id, script] of Object.entries(value)) {
    if (
      id !== "" &&
      isObject(script) &&
      typeof script.name === "string" &&
      typeof script.sourceCode === "string"
    ) {
      out[id] = script as unknown as UserNode;
    }
  }
  return out;
}

/** Where on a panel something is dropped: one of its edges, or its middle. */
export type Zone = "left" | "right" | "top" | "bottom" | "center";

/** The way a key moves from one panel to the next. */
export type Way = "left" | "right" | "up" | "down";

/**
 * One step down the tree: into a split's child, by its index, or from a stack into the
 * tree held by one tab (`page`) of the Tab panel at index `panel` of the stack.
 */
export type Step = number | { panel: number; page: number };

/** Where a node sits in the tree: each step taken from the root. */
export type Path = readonly Step[];

/** A path as text, unique to it, for keys and comparisons. */
export const pathKey = (path: Path): string =>
  path
    .map((step) =>
      typeof step === "number" ? `${step}` : `p${step.panel}t${step.page}`,
    )
    .join(".");

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The most panels a dashboard holds, counting those inside Tab panels. */
export const MOST_PANELS = 100;
/**
 * How deep the tree may go, a stack of tabs counting as one level and a Tab panel's tab
 * as one more.
 */
export const DEEPEST = 8;
/** The longest title a tab of a Tab panel may have. */
export const LONGEST_TITLE = 128;
/** The longest panel type. */
export const LONGEST_TYPE = 128;
/** The most signals a plot or a list of readings shows. */
export const MOST_SIGNALS = 8;
/** The longest name a dashboard may have. */
export const LONGEST_NAME = 64;

const ID = /^[A-Za-z0-9_-]{1,64}$/;

// ── Reading the tree ────────────────────────────────────────────────────────────────

/** The trees a Tab panel's tabs hold, with their tab's index. */
function pagesOf(panel: Panel): [number, Node][] {
  if (panel.kind !== "tab") return [];
  return panel.tabs.flatMap((page, index): [number, Node][] =>
    page.layout ? [[index, page.layout]] : [],
  );
}

/**
 * Every panel, left to right and top to bottom, a Tab panel before the panels its tabs
 * hold, those of hidden tabs too.
 */
export function panelsOf(node: Node | null): Panel[] {
  if (!node) return [];
  if (node.kind === "split")
    return node.children.flatMap((child) => panelsOf(child));
  return node.panels.flatMap((panel) => [
    panel,
    ...pagesOf(panel).flatMap(([, layout]) => panelsOf(layout)),
  ]);
}

/** The panel with `id`, if the tree has it. */
export function findPanel(node: Node | null, id: string): Panel | undefined {
  return panelsOf(node).find((panel) => panel.id === id);
}

/** The path to the stack that holds `id`, or null. */
export function stackPath(node: Node | null, id: string): Step[] | null {
  if (!node) return null;
  if (node.kind === "tabs") {
    if (node.panels.some((panel) => panel.id === id)) return [];
    for (let p = 0; p < node.panels.length; p++) {
      for (const [page, layout] of pagesOf(node.panels[p])) {
        const below = stackPath(layout, id);
        if (below) return [{ panel: p, page }, ...below];
      }
    }
    return null;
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
  for (const step of path) {
    if (!here) return undefined;
    if (typeof step === "number") {
      if (here.kind !== "split") return undefined;
      here = here.children[step];
    } else {
      if (here.kind !== "tabs") return undefined;
      const panel: Panel | undefined = here.panels[step.panel];
      here =
        panel?.kind === "tab"
          ? (panel.tabs[step.page]?.layout ?? undefined)
          : undefined;
    }
  }
  return here;
}

/**
 * How many levels the tree has, a stack of tabs counting as one and the tree a Tab
 * panel's tab holds as one more below its stack.
 */
export function depthOf(node: Node | null): number {
  if (!node) return 0;
  if (node.kind === "split")
    return 1 + Math.max(...node.children.map((child) => depthOf(child)));
  const inner = node.panels.flatMap((panel) =>
    pagesOf(panel).map(([, layout]) => depthOf(layout)),
  );
  return 1 + Math.max(0, ...inner);
}

/** The panels shown: each stack's active one, and what a Tab panel shown shows. */
export function shownPanels(node: Node | null): Panel[] {
  if (!node) return [];
  if (node.kind === "split")
    return node.children.flatMap((child) => shownPanels(child));
  const shown = node.panels[node.active];
  if (!shown) return [];
  if (shown.kind !== "tab") return [shown];
  return [shown, ...shownPanels(shown.tabs[shown.active]?.layout ?? null)];
}

/** Whether the panel `inner` is `outer` or inside it, in one of its tabs. */
export function holds(outer: Panel, inner: string): boolean {
  if (outer.id === inner) return true;
  return pagesOf(outer).some(([, layout]) =>
    panelsOf(layout).some((panel) => panel.id === inner),
  );
}

// ── Changing the tree ───────────────────────────────────────────────────────────────

/** `node` with the node at `path` replaced by what `change` makes of it. */
function replaceAt(
  node: Node,
  path: Path,
  change: (found: Node) => Node | null,
): Node | null {
  if (path.length === 0) return change(node);
  const [step, ...rest] = path;
  if (typeof step !== "number") {
    if (node.kind !== "tabs") return node;
    const panel = node.panels[step.panel];
    const page = panel?.kind === "tab" ? panel.tabs[step.page] : undefined;
    if (panel?.kind !== "tab" || !page?.layout) return node;
    const changed = replaceAt(page.layout, rest, change);
    const tabs = panel.tabs.map((p, i) =>
      i === step.page ? { ...p, layout: changed } : p,
    );
    const panels = node.panels.map((p, i) =>
      i === step.panel ? { ...panel, tabs } : p,
    );
    return { ...node, panels };
  }
  if (node.kind !== "split") return node;
  const child = node.children[step];
  if (!child) return node;
  const changed = replaceAt(child, rest, change);
  const children = [...node.children];
  const sizes = [...node.sizes];
  if (changed === null) {
    children.splice(step, 1);
    sizes.splice(step, 1);
  } else {
    children[step] = changed;
  }
  return tidy({ ...node, children, sizes });
}

/** `node` with the Tab panel `id` replaced by what `change` makes of it. */
function changeTabPanel(
  node: Node | null,
  id: string,
  change: (panel: TabPanel) => TabPanel,
): Node | null {
  return changePanel(node, id, (panel) =>
    panel.kind === "tab" ? change(panel) : panel,
  );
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
  const last = path.at(-1);
  const parent =
    typeof last === "number" ? nodeAt(node, parentPath) : undefined;
  let made: Node | null;
  if (
    typeof last === "number" &&
    parent?.kind === "split" &&
    parent.direction === direction
  ) {
    // One more child of the split already along this line.
    made = replaceAt(node, parentPath, (found) => {
      if (found.kind !== "split") return found;
      const children = [...found.children];
      const sizes = [...found.sizes];
      const half = sizes[last] / 2;
      sizes[last] = half;
      const at = before ? last : last + 1;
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
 * in, nothing changes. A Tab panel is never put inside itself.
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
  if (target !== id && holds(panel, target)) return node;
  let anchor = target;
  if (pathKey(from) === pathKey(to)) {
    const stack = nodeAt(node, from);
    if (zone === "center" || stack?.kind !== "tabs" || stack.panels.length < 2)
      return node;
    // Its own stack, without it, is what it goes beside.
    anchor = stack.panels.find((p) => p.id !== id)?.id ?? target;
  }
  const without = removePanel(node, id);
  return insertPanel(without, panel, anchor, zone);
}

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
  if (node && panelsOf(node).length + countOf(panel) > MOST_PANELS) return node;
  const target = near ?? panelsOf(node).at(-1)?.id ?? null;
  return insertPanel(node, panel, target, zone);
}

/** How many panels `panel` is: itself, and what its tabs hold. */
const countOf = (panel: Panel) =>
  1 + pagesOf(panel).reduce((n, [, layout]) => n + panelsOf(layout).length, 0);

/**
 * Puts `panel` into tab `page` of the Tab panel `tab`: alone, when the tab holds
 * nothing, else at its right, or in its last stack when a split there would nest too
 * deep. Refused when the Tab panel is the panel or inside it, or the dashboard is full.
 */
export function insertIntoPage(
  node: Node | null,
  panel: Panel,
  tab: string,
  page: number,
): Node | null {
  if (!node || holds(panel, tab)) return node;
  if (panelsOf(node).length + countOf(panel) > MOST_PANELS) return node;
  const alone: Tabs = { kind: "tabs", panels: [panel], active: 0 };
  const owner = findPanel(node, tab);
  if (owner?.kind !== "tab" || !owner.tabs[page]) return node;
  const inside = owner.tabs[page].layout;
  const made = changeTabPanel(node, tab, (found) => ({
    ...found,
    active: page,
    tabs: found.tabs.map((p, i) =>
      i !== page
        ? p
        : {
            ...p,
            layout: inside
              ? insertPanel(
                  inside,
                  panel,
                  panelsOf(inside).at(-1)?.id ?? null,
                  "right",
                )
              : alone,
          },
    ),
  }));
  if (!made || depthOf(made) > DEEPEST) {
    if (!inside) return node;
    const last = panelsOf(inside).at(-1)?.id ?? null;
    return changeTabPanel(node, tab, (found) => ({
      ...found,
      active: page,
      tabs: found.tabs.map((p, i) =>
        i === page && p.layout
          ? { ...p, layout: insertPanel(p.layout, panel, last, "center") }
          : p,
      ),
    }));
  }
  return made;
}

/** Moves the panel `id` into tab `page` of the Tab panel `tab`, as `insertIntoPage`. */
export function movePanelToPage(
  node: Node | null,
  id: string,
  tab: string,
  page: number,
): Node | null {
  if (!node) return node;
  const panel = findPanel(node, id);
  if (!panel || holds(panel, tab)) return node;
  const without = removePanel(node, id);
  const moved = insertIntoPage(without, panel, tab, page);
  return moved === without ? node : moved;
}

/** Shows tab `page` of the Tab panel `tab`. */
export function activatePage(
  node: Node | null,
  tab: string,
  page: number,
): Node | null {
  return changeTabPanel(node, tab, (found) =>
    found.active === page || !found.tabs[page]
      ? found
      : { ...found, active: page },
  );
}

/** Adds an empty tab called `title` at the end of the Tab panel `tab`, and shows it. */
export function addPage(
  node: Node | null,
  tab: string,
  title: string,
): Node | null {
  return changeTabPanel(node, tab, (found) => ({
    ...found,
    tabs: [
      ...found.tabs,
      { title: title.slice(0, LONGEST_TITLE), layout: null },
    ],
    active: found.tabs.length,
  }));
}

/** Gives tab `page` of the Tab panel `tab` the title `title`. */
export function renamePage(
  node: Node | null,
  tab: string,
  page: number,
  title: string,
): Node | null {
  const cut = title.trim().slice(0, LONGEST_TITLE);
  return changeTabPanel(node, tab, (found) =>
    !found.tabs[page] || found.tabs[page].title === cut
      ? found
      : {
          ...found,
          tabs: found.tabs.map((p, i) =>
            i === page ? { ...p, title: cut } : p,
          ),
        },
  );
}

/**
 * Takes tab `page` out of the Tab panel `tab`, with everything it holds. The tab beside
 * it is shown, as a browser does.
 */
export function removePage(
  node: Node | null,
  tab: string,
  page: number,
): Node | null {
  return changeTabPanel(node, tab, (found) => {
    if (!found.tabs[page]) return found;
    const tabs = found.tabs.filter((_, i) => i !== page);
    const active =
      found.active > page || found.active === tabs.length
        ? Math.max(found.active - 1, 0)
        : found.active;
    return { ...found, tabs, active };
  });
}

/**
 * Moves tab `from` of the Tab panel `tab` to stand at `to`, keeping the same tab shown.
 */
export function movePage(
  node: Node | null,
  tab: string,
  from: number,
  to: number,
): Node | null {
  return changeTabPanel(node, tab, (found) => {
    if (!found.tabs[from] || to < 0 || to >= found.tabs.length || from === to)
      return found;
    const shown = found.tabs[found.active];
    const tabs = [...found.tabs];
    const [moving] = tabs.splice(from, 1);
    tabs.splice(to, 0, moving);
    return { ...found, tabs, active: Math.max(tabs.indexOf(shown), 0) };
  });
}

/**
 * The panel `id` again, beside itself on `zone`'s edge, with the same settings, as
 * Foxglove's Split right and Split down make one. A Tab panel is copied with nothing in
 * its tabs, since every panel's id is unique. Refused, giving back the same tree, when
 * the panel cannot be copied or the dashboard is full.
 */
export function splitPanel(
  node: Node | null,
  id: string,
  zone: Exclude<Zone, "center">,
  freshId: (panel: Panel) => string,
): { layout: Node | null; id: string | null } {
  const panel = findPanel(node, id);
  if (!node || !panel) return { layout: node, id: null };
  const copy: Panel =
    panel.kind === "tab"
      ? {
          ...panel,
          id: freshId(panel),
          tabs: panel.tabs.map((p) => ({ ...p, layout: null })),
        }
      : ({ ...structuredClone(panel), id: freshId(panel) } as Panel);
  const made = addPanel(node, copy, id, zone);
  return made === node
    ? { layout: node, id: null }
    : { layout: made, id: copy.id };
}

// ── Landing a dragged panel ─────────────────────────────────────────────────────────

/** One of a rect's four edges. */
export type Edge = Exclude<Zone, "center">;

/** Where a dragged panel lands. */
export type Landing =
  /** Beside the stack holding `target`, on one of its edges, or in it as the tab shown. */
  | { kind: "zone"; target: string; zone: Zone }
  /** Into the stack holding `target`, as its tab at `index` (0 to its count of tabs). */
  | { kind: "strip"; target: string; index: number }
  /** A full-height column or a full-width row along the dashboard's own edge. */
  | { kind: "edge"; edge: Edge }
  /** Into tab `page`, which holds nothing yet, of the Tab panel `tab`. */
  | { kind: "page"; tab: string; page: number }
  /** The whole of a dashboard with nothing on it. */
  | { kind: "whole" };

/**
 * Puts `panel` in a stack of its own along the dashboard's `edge`: a full-height column
 * for the left and right, a full-width row for the top and bottom. Along a split already
 * running that way it is one more child, with an equal share taken from the others in
 * proportion; otherwise the dashboard and the panel share the room in halves. Refused,
 * giving back the same tree, when that would nest deeper than the engine keeps.
 */
export function insertAtEdge(
  node: Node | null,
  panel: Panel,
  edge: Edge,
): Node | null {
  const alone: Tabs = { kind: "tabs", panels: [panel], active: 0 };
  if (!node) return alone;
  const direction = AXIS[edge];
  const before = BEFORE[edge];
  if (node.kind === "split" && node.direction === direction) {
    const count = node.children.length;
    const share = 1 / (count + 1);
    const rest = normalised(node.sizes).map((s) => s * (1 - share));
    return {
      ...node,
      children: before ? [alone, ...node.children] : [...node.children, alone],
      sizes: before ? [share, ...rest] : [...rest, share],
    };
  }
  const made: Split = {
    kind: "split",
    direction,
    children: before ? [alone, node] : [node, alone],
    sizes: [0.5, 0.5],
  };
  return depthOf(made) > DEEPEST ? node : made;
}

/** Puts `panel` into the stack holding `target`, as its tab at `index`, shown. */
export function insertIntoStack(
  node: Node,
  panel: Panel,
  target: string,
  index: number,
): Node {
  const path = stackPath(node, target);
  if (!path) return node;
  return (
    replaceAt(node, path, (stack) => {
      if (stack.kind !== "tabs") return stack;
      const at = Math.min(Math.max(Math.round(index), 0), stack.panels.length);
      const panels = [...stack.panels];
      panels.splice(at, 0, panel);
      return { ...stack, panels, active: at };
    }) ?? node
  );
}

/**
 * Moves the panel `id` into the stack holding `target`, to stand before the tab now at
 * `index` (its count of tabs for the end), and shows it. Within its own stack it changes
 * places; dropped where it already stands, nothing changes.
 */
export function movePanelIntoStack(
  node: Node | null,
  id: string,
  target: string,
  index: number,
): Node | null {
  if (!node) return node;
  const panel = findPanel(node, id);
  const from = stackPath(node, id);
  const to = stackPath(node, target);
  if (!panel || !from || !to) return node;
  if (target !== id && holds(panel, target)) return node;
  if (pathKey(from) === pathKey(to)) {
    return (
      replaceAt(node, from, (stack) => {
        if (stack.kind !== "tabs") return stack;
        const at = stack.panels.findIndex((p) => p.id === id);
        const slot = Math.min(
          Math.max(Math.round(index), 0),
          stack.panels.length,
        );
        const into = slot > at ? slot - 1 : slot;
        if (into === at) return stack;
        const panels = stack.panels.filter((p) => p.id !== id);
        panels.splice(into, 0, panel);
        return { ...stack, panels, active: into };
      }) ?? node
    );
  }
  const without = removePanel(node, id);
  return without ? insertIntoStack(without, panel, target, index) : node;
}

/** Moves the panel `id` to the dashboard's `edge`, as `insertAtEdge` puts one. */
export function movePanelToEdge(
  node: Node | null,
  id: string,
  edge: Edge,
): Node | null {
  if (!node) return node;
  const panel = findPanel(node, id);
  if (!panel) return node;
  const without = removePanel(node, id);
  const made = insertAtEdge(without, panel, edge);
  return without && made === without ? node : made;
}

/** Whether two trees are the same arrangement, however they were made. */
const sameTree = (a: Node | null, b: Node | null) =>
  a === b || JSON.stringify(a) === JSON.stringify(b);

/** `made`, unless it is no change or more than the engine keeps: then `node` itself. */
function checked(node: Node | null, made: Node | null): Node | null {
  if (!made || depthOf(made) > DEEPEST || sameTree(node, made)) return node;
  return made;
}

/**
 * The tree with the panel `id`, already on it, moved to `landing`. The same tree, by
 * identity, when that changes nothing or is refused, so a drag can tell there is
 * nothing to drop there.
 */
export function landMoved(
  node: Node | null,
  id: string,
  landing: Landing,
): Node | null {
  if (!node) return node;
  switch (landing.kind) {
    case "zone":
      return checked(node, movePanel(node, id, landing.target, landing.zone));
    case "strip":
      return checked(
        node,
        movePanelIntoStack(node, id, landing.target, landing.index),
      );
    case "edge":
      return checked(node, movePanelToEdge(node, id, landing.edge));
    case "page":
      return checked(
        node,
        movePanelToPage(node, id, landing.tab, landing.page),
      );
    case "whole":
      return node;
  }
}

/**
 * The tree with a new `panel` put at `landing`. The same tree, by identity, when it is
 * refused: the dashboard is full, it would nest too deep, or the place is gone.
 */
export function landPanel(
  node: Node | null,
  panel: Panel,
  landing: Landing,
): Node | null {
  if (node && panelsOf(node).length + countOf(panel) > MOST_PANELS) return node;
  switch (landing.kind) {
    case "whole":
      return node ? node : { kind: "tabs", panels: [panel], active: 0 };
    case "zone":
      return node && stackPath(node, landing.target)
        ? checked(node, insertPanel(node, panel, landing.target, landing.zone))
        : node;
    case "strip":
      return node
        ? checked(
            node,
            insertIntoStack(node, panel, landing.target, landing.index),
          )
        : node;
    case "edge":
      return checked(node, insertAtEdge(node, panel, landing.edge));
    case "page":
      return checked(
        node,
        insertIntoPage(node, panel, landing.tab, landing.page),
      );
  }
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
  path: Step[];
  /** The whole stack, its tab bar included. */
  rect: Rect;
  /** Under its tab bar: where its panel is shown. */
  body: Rect;
  panels: Panel[];
  active: number;
  /** How many Tab panels it is inside: 0 on the dashboard itself. */
  level: number;
}

/** One divider between two children of a split. */
export interface DividerPlace {
  path: Step[];
  /** The child before it. */
  index: number;
  direction: Direction;
  /** The hairline itself, one pixel across. */
  rect: Rect;
  /** The whole split, to turn a pointer's travel into a share of it. */
  span: Rect;
  level: number;
}

/** A Tab panel's tab with nothing in it, shown: somewhere to drop a panel. */
export interface EmptyPagePlace {
  /** The Tab panel's id. */
  tab: string;
  page: number;
  rect: Rect;
  level: number;
}

export interface Placed {
  stacks: StackPlace[];
  dividers: DividerPlace[];
  /** Where each panel shown is drawn, by id. Panels in hidden tabs have none. */
  panels: Map<string, Rect>;
  /** How many Tab panels each panel shown is inside, by id. */
  levels: Map<string, number>;
  /** Tab panels' tabs shown with nothing in them. */
  pages: EmptyPagePlace[];
}

export interface Room {
  /** Height of each stack's tab bar. */
  tabBar: number;
  /** Width of each divider. */
  divider: number;
  /** Height of a Tab panel's own row of tabs, above what its tab shown holds. */
  pageBar: number;
}

/**
 * Where every stack, divider and shown panel sits in `box`. Edges are rounded on their
 * own, so neighbours meet exactly with no gap and no overlap, and every pixel goes to a
 * panel or a divider. A Tab panel shown is placed like any panel, and what its tab shown
 * holds is placed inside it, under its row of tabs. With `maximised`, its stack takes
 * the whole box and nothing else is placed.
 */
export function place(
  node: Node | null,
  box: Rect,
  room: Room,
  maximised: string | null = null,
): Placed {
  const placed: Placed = {
    stacks: [],
    dividers: [],
    panels: new Map(),
    levels: new Map(),
    pages: [],
  };
  if (!node) return placed;
  if (maximised) {
    const path = stackPath(node, maximised);
    const stack = path ? nodeAt(node, path) : undefined;
    if (path && stack?.kind === "tabs") {
      placeStack(stack, path, box, room, placed, 0);
      return placed;
    }
  }
  placeNode(node, [], box, room, placed, 0);
  return placed;
}

/** Where what a Tab panel's tab shown holds goes: its rect under its row of tabs. */
export function pageRect(rect: Rect, room: Room): Rect {
  const bar = Math.min(room.pageBar, rect.height);
  return {
    x: rect.x,
    y: rect.y + bar,
    width: rect.width,
    height: Math.max(rect.height - bar, 0),
  };
}

function placeStack(
  stack: Tabs,
  path: Step[],
  rect: Rect,
  room: Room,
  placed: Placed,
  level: number,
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
    level,
  });
  const shown = stack.panels[stack.active];
  if (!shown) return;
  placed.panels.set(shown.id, body);
  placed.levels.set(shown.id, level);
  if (shown.kind !== "tab" || !shown.tabs[shown.active]) return;
  const inside = pageRect(body, room);
  const layout = shown.tabs[shown.active].layout;
  if (layout) {
    placeNode(
      layout,
      [...path, { panel: stack.active, page: shown.active }],
      inside,
      room,
      placed,
      level + 1,
    );
  } else {
    placed.pages.push({
      tab: shown.id,
      page: shown.active,
      rect: inside,
      level: level + 1,
    });
  }
}

function placeNode(
  node: Node,
  path: Step[],
  rect: Rect,
  room: Room,
  placed: Placed,
  level: number,
) {
  if (node.kind === "tabs") {
    placeStack(node, path, rect, room, placed, level);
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
    placeNode(child, [...path, i], childRect, room, placed, level);
    if (i < node.children.length - 1) {
      placed.dividers.push({
        path,
        index: i,
        direction: node.direction,
        rect: across
          ? { x: end, y: rect.y, width: room.divider, height: rect.height }
          : { x: rect.x, y: end, width: rect.width, height: room.divider },
        span: rect,
        level,
      });
    }
    edge = end + room.divider;
  });
}

/** The stack drawn on top at `point`: the one inside the most Tab panels there. */
export function stackAt(
  placed: Placed,
  point: { x: number; y: number },
): StackPlace | undefined {
  let found: StackPlace | undefined;
  for (const stack of placed.stacks) {
    if (!within(stack.rect, point)) continue;
    if (!found || stack.level > found.level) found = stack;
  }
  return found;
}

/** The empty tab of a Tab panel at `point`, if it is above every stack there. */
export function emptyPageAt(
  placed: Placed,
  point: { x: number; y: number },
): EmptyPagePlace | undefined {
  const stack = stackAt(placed, point);
  return placed.pages.find(
    (page) => within(page.rect, point) && (!stack || page.level > stack.level),
  );
}

const within = (rect: Rect, point: { x: number; y: number }) =>
  point.x >= rect.x &&
  point.x < rect.x + rect.width &&
  point.y >= rect.y &&
  point.y < rect.y + rect.height;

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
function readPanel(
  value: unknown,
  ids: Set<string>,
  depth: number,
): Panel | null {
  if (!isObject(value) || typeof value.id !== "string" || !ID.test(value.id))
    return null;
  if (ids.has(value.id) || ids.size >= MOST_PANELS) return null;
  const id = value.id;
  let panel: Panel | null = null;
  switch (value.kind) {
    case "panel":
      if (
        typeof value.type === "string" &&
        value.type.trim() !== "" &&
        value.type !== "Tab" &&
        value.type.length <= LONGEST_TYPE
      )
        panel = {
          kind: "panel",
          id,
          type: value.type,
          config: isObject(value.config) ? value.config : {},
        };
      break;
    case "tab": {
      // Its id first, so a panel inside it cannot take it.
      ids.add(id);
      const tabs = (Array.isArray(value.tabs) ? value.tabs : [])
        .filter(isObject)
        .map(
          (page): Page => ({
            title:
              typeof page.title === "string"
                ? page.title.slice(0, LONGEST_TITLE)
                : "",
            layout: readNode(page.layout, depth + 1, ids),
          }),
        );
      const active =
        typeof value.active === "number" && Number.isInteger(value.active)
          ? Math.min(Math.max(value.active, 0), Math.max(tabs.length - 1, 0))
          : 0;
      return { kind: "tab", id, tabs, active };
    }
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
      .map((p) => readPanel(p, ids, depth))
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
 * parent, and a name too long is cut. A Tab panel's tab nested deeper than the engine
 * keeps is read as empty.
 */
export function loadDashboard(value: unknown): Dashboard | null {
  if (!isObject(value) || typeof value.id !== "string" || !ID.test(value.id))
    return null;
  const name =
    typeof value.name === "string" && value.name.trim()
      ? value.name.trim().slice(0, LONGEST_NAME)
      : "Dashboard";
  const globalVariables = readVariables(value.globalVariables);
  const userNodes = readUserNodes(value.userNodes);
  return {
    id: value.id,
    name,
    layout: readNode(value.layout, 1, new Set()),
    ...(Object.keys(globalVariables).length > 0 ? { globalVariables } : {}),
    ...(Object.keys(userNodes).length > 0 ? { userNodes } : {}),
  };
}

/** A dashboard as the engine takes it. */
export function serializeDashboard(dashboard: Dashboard): string {
  return JSON.stringify(dashboard);
}
