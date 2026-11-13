/**
 * What value range each plot shows when it is left to choose for itself.
 *
 * Like `strokes.ts`, this is plain arithmetic with no canvas, so it can be tested on
 * its own.
 */

import type { Extent } from "./strokes";

/** How quickly a lane's range shrinks back after a spike leaves the window, per frame. */
const RANGE_RELAX = 0.02;

/**
 * A range edge closer to where it is heading than this share of the range's size is
 * moved straight onto it. Without this an easing range would creep forever and the
 * plot could never stop redrawing.
 */
const SNAP = 0.001;

export interface ValueRange {
  lo: number;
  hi: number;
}

/**
 * The value range each lane is drawn with.
 *
 * A range grows at once, so nothing is ever drawn outside its lane, and shrinks
 * gradually, so a lane does not jump every time a spike scrolls out of view.
 */
export class LaneRanges {
  private readonly ranges = new Map<string, ValueRange>();
  private moving = false;

  /** Call before easing the lanes of a new frame. */
  startFrame(): void {
    this.moving = false;
  }

  /**
   * True when no range changed gradually since `startFrame`: drawing the same data
   * again would give the same picture.
   */
  get settled(): boolean {
    return !this.moving;
  }

  /**
   * Drops what is remembered about a lane, so its next range is taken as it comes.
   * Used while a plot's range is fixed by hand: when it is released, the plot should
   * show what is in view, not ease there from wherever it was before.
   */
  forget(key: string): void {
    this.ranges.delete(key);
  }

  /** The range to draw lane `key` with this frame, given what is in view. */
  ease(key: string, extent: Extent): ValueRange {
    const range = this.ranges.get(key);
    // Nothing in view had a finite value: keep whatever range the lane had.
    if (extent.empty) return range ?? { lo: -1, hi: 1 };
    const { lo, hi } = extent;
    if (!range) {
      const fresh = { lo, hi };
      this.ranges.set(key, fresh);
      return fresh;
    }
    const snap = (range.hi - range.lo) * SNAP;
    range.lo = lo < range.lo ? lo : this.relax(range.lo, lo, snap);
    range.hi = hi > range.hi ? hi : this.relax(range.hi, hi, snap);
    return range;
  }

  /** Moves an edge part of the way to `target`, or onto it once it is close. */
  private relax(edge: number, target: number, snap: number): number {
    const next = edge + (target - edge) * RANGE_RELAX;
    if (Math.abs(target - next) <= snap) return target;
    this.moving = true;
    return next;
  }
}
