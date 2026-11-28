/**
 * The timeline's keys, which are Foxglove's: Space plays and pauses; ← and → step
 * 100 ms, 10 ms with Shift and 500 ms with Alt; Home and End go to the ends; Shift ↑
 * and ↓ change speed; Command E marks an event. An editor's J, K and L shuttle and
 * I and O set a range's ends, since none of them means anything in Foxglove.
 *
 * Nothing here animates: a key changes the playhead at once.
 */

/** What a key press asks the timeline to do. */
export type KeyAction =
  | { kind: "toggle-play" }
  | { kind: "step"; ms: number }
  | { kind: "go-to-start" }
  | { kind: "go-to-end" }
  | { kind: "speed"; by: 1 | -1 }
  | { kind: "mark-event" }
  | { kind: "range-start" }
  | { kind: "range-end" }
  | { kind: "shuttle"; direction: -1 | 0 | 1 };

/** The parts of a keyboard event the timeline reads. */
export interface KeyPress {
  key: string;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
}

/** How far an arrow key moves the playhead, in milliseconds. */
export function stepSize(press: KeyPress): number {
  if (press.altKey) return 500;
  if (press.shiftKey) return 10;
  return 100;
}

/** What `press` means, or null for a key the timeline has no use for. */
export function keyAction(press: KeyPress): KeyAction | null {
  const command = press.metaKey || press.ctrlKey;
  const key = press.key.length === 1 ? press.key.toLowerCase() : press.key;
  if (command) return key === "e" ? { kind: "mark-event" } : null;

  switch (key) {
    case " ":
      return { kind: "toggle-play" };
    case "ArrowLeft":
      return { kind: "step", ms: -stepSize(press) };
    case "ArrowRight":
      return { kind: "step", ms: stepSize(press) };
    case "ArrowUp":
      return press.shiftKey ? { kind: "speed", by: 1 } : null;
    case "ArrowDown":
      return press.shiftKey ? { kind: "speed", by: -1 } : null;
    case "Home":
      return { kind: "go-to-start" };
    case "End":
      return { kind: "go-to-end" };
    case "i":
      return { kind: "range-start" };
    case "o":
      return { kind: "range-end" };
    case "j":
      return { kind: "shuttle", direction: -1 };
    case "k":
      return { kind: "shuttle", direction: 0 };
    case "l":
      return { kind: "shuttle", direction: 1 };
    default:
      return null;
  }
}

/** Playback speeds, slowest first: Foxglove's set. */
export const SPEEDS = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 0.8, 1, 2, 3, 5];

/**
 * The speed one step faster (`by` 1) or slower (-1) than `current`, holding at the
 * ends. A speed not in the set moves to its nearest neighbour in that direction.
 */
export function nextSpeed(current: number, by: 1 | -1): number {
  if (by === 1) return SPEEDS.find((s) => s > current) ?? SPEEDS.at(-1) ?? 1;
  return SPEEDS.findLast((s) => s < current) ?? SPEEDS[0];
}

/** `tMs` held within the recording. */
export function clampTime(tMs: number, startMs: number, endMs: number): number {
  return Math.min(endMs, Math.max(startMs, tMs));
}

/**
 * Where the playhead goes after a step, rounded to the whole millisecond so that
 * repeated steps land on the round times the person expects.
 */
export function stepped(
  tMs: number,
  ms: number,
  startMs: number,
  endMs: number,
): number {
  return clampTime(Math.round(tMs + ms), startMs, endMs);
}
