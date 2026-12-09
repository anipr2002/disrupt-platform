/**
 * Where the timeline's cards place things: the drive's tracks sliding under a playhead
 * held in the middle, a stretch of the rover's recording laid across a card, the gap
 * and the events on it, and the light the filmstrips' playhead throws. Kept apart from
 * React so each can be checked without a browser.
 */

/** The card's width, in its own pixels. */
export const CARD = 560;

/** The drive's tracks: seconds to pixels, and the playhead held at the middle. */
export const SLIDING = { pxPerS: 64, head: CARD / 2 } as const;

/** Where the tracks start, so that the moment `t` lies under the playhead at `head`. */
export function slideTo(t: number, pxPerS: number, head: number): number {
  return head - t * pxPerS;
}

/**
 * Which copies of a recording `lengthPx` wide, laid end to end, a card `card` wide
 * needs so that no part of it is ever bare while the recording slides under a playhead
 * at `head`: copy `k` starts `k * lengthPx` after where the tracks start.
 */
export function copiesFor(
  lengthPx: number,
  head: number,
  card: number,
): number[] {
  if (lengthPx <= 0) return [0];
  const first = -Math.ceil(head / lengthPx);
  const last = Math.ceil((card - head) / lengthPx);
  return Array.from({ length: last - first + 1 }, (_, i) => first + i);
}

/** A mark on the ruler: a tick each second, and the time written every `every` s. */
export interface Mark {
  s: number;
  label: string | null;
}

/** The ruler over `length` seconds: one mark a second, named every `every` seconds. */
export function rulerMarks(length: number, every = 5): Mark[] {
  return Array.from({ length: Math.floor(length) + 1 }, (_, s) => ({
    s,
    label:
      s % every === 0
        ? `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`
        : null,
  }));
}

/** A stretch of a recording laid across a card: `from`–`to` s over `width` px at `left`. */
export interface View {
  from: number;
  to: number;
  left: number;
  width: number;
}

/** The rover's minute, as the gaps, events and export cards lay it out. */
export const ROVER: View = { from: 0, to: 60, left: 32, width: 600 };

/** The pixel, in the card, of `t` seconds. */
export function xOf(t: number, view: View): number {
  return view.left + ((t - view.from) / (view.to - view.from)) * view.width;
}

/** The columns of a track `columns` wide that the stretches `[from, to)` s cover. */
export function columnsOf(
  stretches: readonly (readonly [number, number])[],
  view: View,
  columns: number,
): [number, number][] {
  const per = (view.to - view.from) / columns;
  return stretches.map(([a, b]) => [
    Math.max(0, Math.floor((a - view.from) / per)),
    Math.min(columns, Math.ceil((b - view.from) / per)),
  ]);
}

/** Where `/gps/fix` went quiet in the rover's recording, against its usual 5.0 Hz. */
export const GAP = { from: 21.4, to: 25.0, rate: 5 } as const;

/** The overcurrent event, before and after its end is dragged to where it stopped. */
export const OVERCURRENT = { from: 31, to: 36.2, dragged: 38.4 } as const;

/** The rover's other events, each over the stretch it covers. */
export const EVENTS = [
  { name: "gnss-lost", from: GAP.from, to: GAP.to },
  { name: "docked", from: 52, to: 59 },
] as const;

/** The range shift-dragged and written to a new file. */
export const RANGE = { from: 12, to: 38 } as const;

/**
 * The light over the filmstrips: clear for `clear` px either side of the playhead at
 * `x`, dimmed by `dim` beyond, the change over `soft` px, as a CSS gradient.
 */
export function spotlight(
  x: number,
  { clear = 34, soft = 70, dim = "rgb(0 0 0 / 0.55)" } = {},
): string {
  const a = x - clear - soft;
  const b = x - clear;
  const c = x + clear;
  const d = x + clear + soft;
  const px = (n: number) => `${n.toFixed(1)}px`;
  return `linear-gradient(to right, ${dim} ${px(a)}, transparent ${px(b)}, transparent ${px(c)}, ${dim} ${px(d)})`;
}

/** The top of each of a stack of rows `heights` tall, the first at `start`, `gap` apart. */
export function stackTops(
  heights: readonly number[],
  start: number,
  gap: number,
): number[] {
  let top = start;
  return heights.map((height) => {
    const at = top;
    top += height + gap;
    return at;
  });
}
