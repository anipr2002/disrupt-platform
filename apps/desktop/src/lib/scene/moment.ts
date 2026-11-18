/**
 * Which moment the scene shows, so it matches the plots beside it, as the camera
 * under them does: the moment under the pointer while it is over the plots; else the
 * machine live, while the plots follow live data; else the right-hand edge of what
 * they show, which for a recording played back to its end is its last moment.
 */

/** Where the plots are in time, written by their drawing loop every frame. */
export interface PlotCursor {
  /** The stretch of time on screen, in nanoseconds since 1970. */
  t0Ns: bigint;
  t1Ns: bigint;
  /** Whether the plots follow the newest data. */
  following: boolean;
  /** The moment under the pointer while it is over the plots. */
  pointerNs: bigint | null;
}

export interface Moment {
  /** Null before the plots have shown anything. */
  tNs: bigint | null;
  /** True while the scene follows the machine live. */
  live: boolean;
}

/**
 * The moment to show for `cursor`, the plots' place in time, or the newest data when
 * there are no plots yet. A recording played back is never live.
 */
export function sceneMoment(
  cursor: PlotCursor | null,
  playback: boolean,
): Moment {
  if (!cursor) return { tNs: null, live: !playback };
  if (cursor.pointerNs !== null) return { tNs: cursor.pointerNs, live: false };
  return { tNs: cursor.t1Ns, live: cursor.following && !playback };
}

/** A key that changes when the moment shown does, so the same moment is not asked twice. */
export function momentKey(moment: Moment): string {
  return `${moment.live ? "live" : "at"}|${moment.tNs ?? "none"}`;
}
