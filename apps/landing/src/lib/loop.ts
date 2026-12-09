/**
 * The scenes the cards play: a few steps, each held for its own time, then round
 * again. Kept apart from React so the timing can be checked without a browser.
 */

/** Which step is showing `elapsed` ms after the loop began, the loop going round. */
export function stepAt(elapsed: number, durations: readonly number[]): number {
  if (durations.length === 0) return 0;
  const total = durations.reduce((sum, d) => sum + Math.max(0, d), 0);
  if (total <= 0) return 0;
  let t = ((elapsed % total) + total) % total;
  for (let i = 0; i < durations.length; i++) {
    const d = Math.max(0, durations[i] ?? 0);
    if (t < d) return i;
    t -= d;
  }
  return durations.length - 1;
}

/**
 * The step a card shows: the one its scene has reached while it plays, or `still`,
 * the step that shows the most, while it waits at the side of its row or for someone
 * who asked for less motion.
 */
export function shownStep({
  step,
  still,
  playing,
  reduced,
}: {
  step: number;
  still: number;
  playing: boolean;
  reduced: boolean;
}): number {
  return reduced || !playing ? still : step;
}
