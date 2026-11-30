/**
 * Where a new panel goes when nobody pointed at a place: beside the panel named, or the
 * largest on the page, along its longer side; and as a tab in its stack when splitting
 * would leave either half too small to read. Kept free of React so the rule can be
 * tested.
 */

import type { Placed, Rect, Zone } from "./layout";

/** Narrower than this, a panel's half is too small to read: it is stacked instead. */
export const LEAST_WIDTH = 320;
/** Shorter than this, the same. */
export const LEAST_HEIGHT = 200;

/** Where a new panel goes: beside or into the stack of `near`, on `zone`. */
export interface Spot {
  near: string | null;
  zone: Zone;
}

/** The side of `rect` a new panel splits along: its longer one. */
export function longerSide(rect: Rect): Exclude<Zone, "center"> {
  return rect.height > rect.width ? "bottom" : "right";
}

/**
 * Where a new panel goes: beside `near` when it is shown, else beside the largest panel
 * shown, split along its longer side, or its shorter when halving the longer would
 * leave less than `LEAST_WIDTH` across or `LEAST_HEIGHT` down; into its stack, as a
 * tab, when neither leaves enough. Nowhere named when nothing is shown.
 */
export function spotFor(placed: Placed | null, near: string | null): Spot {
  const rects = placed?.panels;
  let id = near && rects?.has(near) ? near : null;
  if (!id && rects) {
    let most = -1;
    for (const [panel, rect] of rects) {
      const area = rect.width * rect.height;
      if (area > most) {
        most = area;
        id = panel;
      }
    }
  }
  const rect = id ? rects?.get(id) : undefined;
  if (!id || !rect) return { near: id, zone: "right" };
  const roomy = (zone: Exclude<Zone, "center">) =>
    zone === "right"
      ? rect.width / 2 >= LEAST_WIDTH
      : rect.height / 2 >= LEAST_HEIGHT;
  const longer = longerSide(rect);
  const shorter = longer === "right" ? "bottom" : "right";
  if (roomy(longer)) return { near: id, zone: longer };
  if (roomy(shorter)) return { near: id, zone: shorter };
  return { near: id, zone: "center" };
}
