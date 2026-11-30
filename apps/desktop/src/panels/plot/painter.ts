/**
 * Draws every Plot panel on the page with one WebGL context, and one loop.
 *
 * WebKit keeps at most sixteen WebGL contexts a page and loses the oldest past that, and
 * a dashboard's 3D panels need theirs. So each Plot panel has a plain 2D canvas of its
 * own, and the app's trace renderer (`components/trace-panel/renderer.ts`) draws all of
 * them, stacked, on one canvas that is never on the page; each panel's part is then
 * copied into its own canvas. A panel needs nothing from the others or from the
 * dashboard around it.
 *
 * Each frame the loop measures every plot first and then writes, so there is one layout
 * a frame however many plots there are; asks each what to draw at its size in device
 * pixels; and draws only when something changed.
 */

import {
  type LaneDrawn,
  type LaneScene,
  TraceRenderer,
} from "@/components/trace-panel/renderer";
import type { Frame } from "@/lib/datalink/frame";

/** What one plot draws this frame. */
export interface Lane {
  series: LaneScene["series"];
  fixed: LaneScene["fixed"];
  frame: Frame | null;
  /** Its time ticks, as fractions of its width. */
  timeTicks: readonly number[];
  maxTicks: number;
  /** True when its frame is new since it last drew. */
  fresh: boolean;
}

/** One plot on the page. */
export interface Target {
  /** The plot's area, which its canvas covers. */
  body: HTMLElement;
  canvas: HTMLCanvasElement;
  /** What to draw at this many device pixels across and down, or null for nothing. */
  prepare(cols: number, rows: number, box: DOMRect): Lane | null;
  /** What was drawn, for its value axis. */
  drawn(lane: LaneDrawn): void;
}

const targets = new Map<string, Target>();
let renderer: TraceRenderer | null = null;
let atlas: HTMLCanvasElement | null = null;
let frame = 0;
let drawnScene = "";
let settled = true;

/** Whether `element` is on screen: not in a tab that is not shown. */
function onScreen(element: HTMLElement): boolean {
  return typeof element.checkVisibility === "function"
    ? element.checkVisibility({ visibilityProperty: true })
    : element.getClientRects().length > 0;
}

function tick() {
  frame = targets.size > 0 ? requestAnimationFrame(tick) : 0;
  if (!renderer || !atlas) return;
  const ratio = window.devicePixelRatio || 1;

  const measured: { id: string; target: Target; box: DOMRect }[] = [];
  for (const [id, target] of targets) {
    if (!onScreen(target.body)) continue;
    const box = target.body.getBoundingClientRect();
    if (box.width >= 1 && box.height >= 1) measured.push({ id, target, box });
  }

  let fresh = false;
  let width = 1;
  let height = 0;
  const lanes: (LaneScene & { target: Target })[] = [];
  for (const { id, target, box } of measured) {
    const cols = Math.max(1, Math.round(box.width * ratio));
    const rows = Math.max(1, Math.round(box.height * ratio));
    const lane = target.prepare(cols, rows, box);
    if (!lane) continue;
    fresh ||= lane.fresh;
    lanes.push({
      // A range eases down only while the same signals are shown: other signals (a
      // path changed, or a variable in it) are fitted at once, not eased towards from
      // values that are no longer plotted.
      key: `${id}|${lane.series.map((s) => s.signalId).join(",")}`,
      top: height,
      rows,
      left: 0,
      cols,
      fixed: lane.fixed,
      series: lane.series,
      maxTicks: lane.maxTicks,
      frame: lane.frame,
      timeTicks: lane.timeTicks,
      target,
    });
    width = Math.max(width, cols);
    height += rows;
  }
  if (lanes.length === 0) return;

  if (atlas.width !== width || atlas.height !== height) {
    atlas.width = width;
    atlas.height = height;
    fresh = true;
  }
  for (const lane of lanes) {
    const canvas = lane.target.canvas;
    if (canvas.width !== lane.cols || canvas.height !== lane.rows) {
      canvas.width = lane.cols ?? 1;
      canvas.height = lane.rows;
      fresh = true;
    }
  }
  const scene = JSON.stringify(
    lanes.map(({ frame: _frame, target: _target, ...lane }) => lane),
  );
  if (!fresh && settled && scene === drawnScene) return;
  drawnScene = scene;

  const stats = renderer.draw(null, lanes);
  settled = stats.settled;
  const byKey = new Map(stats.lanes.map((lane) => [lane.key, lane]));
  for (const lane of lanes) {
    const drawn = byKey.get(lane.key);
    if (drawn) lane.target.drawn(drawn);
    const context = lane.target.canvas.getContext("2d");
    if (!context) continue;
    const cols = lane.cols ?? 1;
    context.clearRect(0, 0, cols, lane.rows);
    context.drawImage(
      atlas,
      0,
      lane.top,
      cols,
      lane.rows,
      0,
      0,
      cols,
      lane.rows,
    );
  }
}

/**
 * Draws plot `id` from now on, as `target` says, until the function given back is
 * called.
 */
export function paint(id: string, target: Target): () => void {
  if (!renderer) {
    atlas = document.createElement("canvas");
    renderer = new TraceRenderer(atlas);
  }
  targets.set(id, target);
  drawnScene = "";
  if (frame === 0) frame = requestAnimationFrame(tick);
  return () => {
    if (targets.get(id) === target) targets.delete(id);
    drawnScene = "";
    if (targets.size === 0 && frame !== 0) {
      cancelAnimationFrame(frame);
      frame = 0;
    }
  };
}
