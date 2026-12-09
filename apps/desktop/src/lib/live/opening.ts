/**
 * A recording being opened, from the press that opens it until everything the page
 * shows of it has been read: the engine reading the file's index, then each panel
 * that reads the whole recording (Plot, Map) saying it is done. The loading screen
 * (`recording-loader.tsx`) covers the page for that long, the owner's ask (2026-12-08).
 *
 * Panels say they are busy through a ledger outside React, so a panel drawn by its own
 * loop can say so from there. Kept free of the DOM so the rules can be tested.
 */

/** How long the screen waits before it shows: a quick open never flashes it. */
export const SHOWN_AFTER_MS = 150;
/**
 * How long the page must stay quiet once the engine has opened the recording before
 * the screen lifts: long enough for the panels to be drawn and say they are reading.
 */
export const SETTLE_MS = 300;
/**
 * The longest the screen holds the page once the recording is open. Past it the page
 * shows anyway, and a panel still reading says so itself.
 */
export const MOST_MS = 20_000;

/** A recording being opened, as the window knows it. */
export interface Opening {
  /** What is being opened, as a person would name it. */
  name: string;
  /** When it was asked for, from `performance.now()`. */
  startedMs: number;
  /** When the engine had it open; null while it is still reading its index. */
  openedMs: number | null;
}

/**
 * Where an opening stands: the engine reading the recording, the panels reading it,
 * or done.
 */
export type OpeningPhase = "opening" | "reading" | "done";

/** What the page knows at `nowMs`, all times from `performance.now()`. */
export interface OpeningAt {
  openedMs: number | null;
  nowMs: number;
  /** How many panels say they are reading. */
  busy: number;
  /** When the last panel stopped reading; null if none has. */
  quietSinceMs: number | null;
}

/** Where an opening stands at a moment. */
export function openingPhase({
  openedMs,
  nowMs,
  busy,
  quietSinceMs,
}: OpeningAt): OpeningPhase {
  if (openedMs === null) return "opening";
  if (nowMs - openedMs >= MOST_MS) return "done";
  if (busy > 0) return "reading";
  const quietFrom = Math.max(openedMs, quietSinceMs ?? openedMs);
  return nowMs - quietFrom >= SETTLE_MS ? "done" : "reading";
}

/** How much of the logo is in colour at each phase, as a fraction of its width. */
export const FILLED: Record<OpeningPhase, number> = {
  opening: 0.55,
  reading: 0.9,
  done: 1,
};

/**
 * How long the colour takes to reach each phase's share of the logo. Slow while
 * waiting, so it keeps moving however long the engine takes, and unhurried once done
 * (the owner asked for it slower, 2026-12-09).
 */
export const FILL_MS: Record<OpeningPhase, number> = {
  opening: 8_000,
  reading: 6_000,
  done: 700,
};

/**
 * The least time the screen stays once it has shown, so a recording that opens just
 * after it appears does not flash the colour across and away.
 */
export const LEAST_SHOWN_MS = 1_200;

/**
 * How long after the opening is done the screen lifts: at once if it never showed;
 * otherwise once the colour has filled the rest of the logo, and not before it has
 * been up for `LEAST_SHOWN_MS`.
 */
export function liftAfterMs(shownAtMs: number | null, nowMs: number): number {
  if (shownAtMs === null) return 0;
  return Math.max(FILL_MS.done, LEAST_SHOWN_MS - (nowMs - shownAtMs));
}

/** The name of what `paths` opens: one file's name, or how many there are. */
export function openingName(paths: readonly string[]): string {
  if (paths.length !== 1) return `${paths.length} recordings`;
  const path = paths[0] ?? "";
  const tail = path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
  return decodeURIComponent(tail.split(/[?#]/)[0] ?? tail);
}

// ── The ledger of panels still reading ──────────────────────────────────────────────

const busy = new Set<string>();
const listeners = new Set<() => void>();
let quietSince: number | null = null;

/**
 * Says whether the panel named `key` is still reading the recording. Saying the same
 * twice changes nothing.
 */
export function setBusy(key: string, reading: boolean, nowMs = now()): void {
  const had = busy.has(key);
  if (had === reading) return;
  if (reading) busy.add(key);
  else {
    busy.delete(key);
    if (busy.size === 0) quietSince = nowMs;
  }
  for (const listener of listeners) listener();
}

/** How many panels are reading, and since when none has been. */
export function busyNow(): { busy: number; quietSinceMs: number | null } {
  return { busy: busy.size, quietSinceMs: quietSince };
}

/** Calls `listener` whenever a panel starts or stops reading; returns the unsubscribe. */
export function onBusy(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Forgets every panel, as between tests. */
export function resetBusy(): void {
  busy.clear();
  quietSince = null;
}

const now = () =>
  typeof performance === "undefined" ? Date.now() : performance.now();
