/**
 * The made-up tracks the timeline's cards draw, and the measured numbers their stat
 * cards show. Kept apart from React so each can be checked without a browser.
 */

import { wave } from "./signals";

/**
 * How full each of `columns` columns of a track is, between 0 and 1: steady with a
 * little wobble, the same on every visit, and empty over each gap `[from, to)`.
 */
export function density(
  seed: number,
  columns: number,
  gaps: readonly (readonly [number, number])[] = [],
): number[] {
  return Array.from({ length: columns }, (_, i) =>
    gaps.some(([a, b]) => i >= a && i < b)
      ? 0
      : Math.min(
          1,
          Math.max(
            0.2,
            0.62 + 0.22 * wave(seed, i * 0.35) + 0.1 * wave(seed + 7, i * 1.7),
          ),
        ),
  );
}

/**
 * The timeline's memory over a very large recording, as `docs/learnings.md` measured
 * it on 2026-12-01: a generated recording of 49.9 M messages (949 MB) peaked at
 * 235 MB with its times kept as counts in buckets, against 1.34 GB when every
 * message's time was kept.
 */
export const MEMORY = {
  messages: 49_900_000,
  fileMegabytes: 949,
  beforeMegabytes: 1340,
  afterMegabytes: 235,
  firstTracksSeconds: 1.75,
  firstTracksBeforeSeconds: 2.3,
} as const;

/** Above this many messages the timeline keeps counts rather than every time. */
export const EXACT_UNTIL = 10_000_000;

/**
 * Megabytes held after reading `messages` messages: growing with every time kept
 * before, and after, growing only until counts take over, then held flat.
 */
export function memoryAt(messages: number, way: "before" | "after"): number {
  const share = Math.min(1, Math.max(0, messages / MEMORY.messages));
  if (way === "before") return share * MEMORY.beforeMegabytes;
  const until = EXACT_UNTIL / MEMORY.messages;
  return share >= until
    ? MEMORY.afterMegabytes
    : MEMORY.afterMegabytes * Math.sin((share / until) * (Math.PI / 2));
}

/**
 * Opening a recording from the platform at 20 Mbps, before and after its message
 * indexes were read exactly by range (`docs/learnings.md`, 2026-12-02): the first
 * tracks of the 1.00 GB benchmark recording.
 */
export const REMOTE = {
  fileMegabytes: 1000,
  before: { megabytes: 954, requests: 908, seconds: 382 },
  after: { megabytes: 1.57, requests: 8, seconds: 0.77 },
} as const;
