/**
 * Where a panel dragged over a dashboard would land, from where the pointer is, and what
 * to outline for it, as React Mosaic shows its drop targets: over a panel, its four edges
 * and its middle; along the dashboard's own edges, a full-height column or full-width
 * row; in a stack's tab bar, between two tabs. Worked out from where everything was
 * placed (`place`), never measured, but for the tabs' own widths, which the caller reads
 * from the page. Kept free of React and the page so the rules can be tested.
 */

import {
  dropZone,
  type Edge,
  emptyPageAt,
  type Landing,
  type Placed,
  type Rect,
  type StackPlace,
  stackAt,
  type Zone,
} from "./layout";

/**
 * How near the dashboard's own edge the pointer must be for a drop along it: at the
 * sides and the bottom, and at the top, where the tab bars are, less, so a tab bar of
 * the top row still takes a panel between its tabs.
 */
export const EDGE_BAND = { side: 24, top: 10 };

/** Where one tab of a stack's tab bar runs, across. */
export interface TabExtent {
  left: number;
  right: number;
}

export interface Aim {
  landing: Landing;
  /**
   * The area the panel will take, to outline; null for a drop along the dashboard's
   * edge, whose share depends on the tree, so the caller works it out from the result.
   */
  outline: Rect | null;
  /** For a drop between tabs: the line drawn where it will stand. */
  caret: Rect | null;
}

export interface AimOptions {
  /** The dashboard has nothing on it: anywhere on it takes the panel whole. */
  empty: boolean;
  /** Drops along the dashboard's own edges are offered; not while a panel fills it. */
  edges: boolean;
  /** Width of a divider, so a half outlined is the half the split will give. */
  divider: number;
  /** Height of a stack's tab bar. */
  tabBar: number;
  /** Where the tabs of `stack` run, left to right. */
  tabs: (stack: StackPlace) => readonly TabExtent[];
}

/** The edge of `box` that `at` is within the band of, if any. */
export function edgeAt(box: Rect, at: { x: number; y: number }): Edge | null {
  if (at.x - box.x < EDGE_BAND.side) return "left";
  if (box.x + box.width - at.x < EDGE_BAND.side) return "right";
  if (at.y - box.y < EDGE_BAND.top) return "top";
  if (box.y + box.height - at.y < EDGE_BAND.side) return "bottom";
  return null;
}

/**
 * The part of a stack's `rect` a panel dropped on `zone` will take: the half a split of
 * it gives that side, the divider between them counted, or all of it for the middle.
 */
export function zoneOutline(rect: Rect, zone: Zone, divider: number): Rect {
  if (zone === "center") return rect;
  const across = zone === "left" || zone === "right";
  const length = across ? rect.width : rect.height;
  const usable = Math.max(length - divider, 0);
  const first = Math.round(usable / 2);
  const second = usable - first;
  switch (zone) {
    case "left":
      return { ...rect, width: first };
    case "right":
      return { ...rect, x: rect.x + rect.width - second, width: second };
    case "top":
      return { ...rect, height: first };
    case "bottom":
      return { ...rect, y: rect.y + rect.height - second, height: second };
  }
}

/** Which gap between `tabs` the pointer at `x` is nearest: 0 before the first. */
export function tabSlot(tabs: readonly TabExtent[], x: number): number {
  let slot = 0;
  for (const tab of tabs) if ((tab.left + tab.right) / 2 < x) slot++;
  return slot;
}

/**
 * Where a panel dragged to `at` (in the dashboard's own coordinates, as `box` is) would
 * land, or null where nothing takes it. Whether the drop would change anything is the
 * caller's to ask of the tree (`landMoved`, `landPanel`).
 */
export function aimAt(
  placed: Placed,
  at: { x: number; y: number },
  box: Rect,
  options: AimOptions,
): Aim | null {
  const inside =
    at.x >= box.x &&
    at.x < box.x + box.width &&
    at.y >= box.y &&
    at.y < box.y + box.height;
  if (!inside) return null;
  if (options.empty)
    return { landing: { kind: "whole" }, outline: box, caret: null };
  if (options.edges) {
    const edge = edgeAt(box, at);
    if (edge)
      return { landing: { kind: "edge", edge }, outline: null, caret: null };
  }
  // A Tab panel's empty tab, shown above the stacks under it, takes the panel whole.
  const page = emptyPageAt(placed, at);
  if (page)
    return {
      landing: { kind: "page", tab: page.tab, page: page.page },
      outline: page.rect,
      caret: null,
    };
  // The stack drawn on top: inside a Tab panel, the one in its tab shown.
  const stack = stackAt(placed, at);
  const shown = stack?.panels[stack.active];
  if (!stack || !shown) return null;
  if (at.y >= stack.body.y) {
    const zone = dropZone(stack.body, at);
    return {
      landing: { kind: "zone", target: shown.id, zone },
      outline: zoneOutline(stack.rect, zone, options.divider),
      caret: null,
    };
  }
  // Over the tab bar: between two tabs, where the pointer is nearest.
  const tabs = options.tabs(stack);
  const index = tabSlot(tabs, at.x);
  const edgeX =
    tabs.length === 0
      ? stack.rect.x
      : index === 0
        ? tabs[0].left
        : tabs[index - 1].right;
  const x = Math.min(
    Math.max(edgeX - 1, stack.rect.x),
    stack.rect.x + stack.rect.width - 2,
  );
  const inset = Math.round(options.tabBar / 4);
  return {
    landing: { kind: "strip", target: shown.id, index },
    outline: stack.rect,
    caret: {
      x,
      y: stack.rect.y + inset,
      width: 2,
      height: Math.max(options.tabBar - 2 * inset, 0),
    },
  };
}
