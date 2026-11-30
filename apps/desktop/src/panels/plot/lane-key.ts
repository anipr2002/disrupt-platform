/**
 * What names a plot's lane to the trace renderer from one frame to the next. Free of the
 * canvas, so it can be tested on its own.
 */

/**
 * The key of plot `id` drawing `series`. A range eases down only while the same signals
 * are shown: other signals (a path changed, or a variable in it) make another key, so
 * they are fitted at once, not eased towards from values that are no longer plotted.
 */
export function laneKey(
  id: string,
  series: readonly { signalId: number }[],
): string {
  return `${id}|${series.map((s) => s.signalId).join(",")}`;
}
