/**
 * A slice Shift-dragged on the timeline's tracks: its ends kept in order, and what each
 * topic did over it, from the timeline processor's counts of that stretch as one column
 * (`{"what": "density", "columns": 1}`), for the assistant to be asked about.
 */

import type { SliceTrack } from "@/lib/workbench/assistant-slice";
import type { Density } from "./density";
import type { TrackInfo } from "./listing";
import { orderedRange, type Range } from "./view";

/**
 * The slice between where a Shift-drag began and where the pointer is, in order, or
 * null while they are less than `leastMs` apart (a press, not a drag).
 */
export function sliceBetween(
  anchorMs: number,
  atMs: number,
  leastMs = 0,
): Range | null {
  if (Math.abs(atMs - anchorMs) <= leastMs) return null;
  return orderedRange(anchorMs, atMs);
}

/** A count of times in words: once, twice, then "3 times". */
function times(n: number): string {
  if (n === 1) return "once";
  if (n === 2) return "twice";
  return `${n.toLocaleString("en-US")} times`;
}

/** Level names as the Log panel gives them, by the processor's numbers. */
const LEVELS = ["", "Debug", "Info", "Warn", "Error", "Fatal"];

/**
 * What each track did over `[fromNs, toNs)`, from an answer of counts with one column
 * asked for those tracks in that order: its messages and their rate, the time it went
 * quiet inside the slice, and a log's most severe level.
 */
export function sliceTracks(
  tracks: readonly TrackInfo[],
  density: Density,
  fromNs: bigint,
  toNs: bigint,
): SliceTrack[] {
  const seconds = Number(toNs - fromNs) / 1e9;
  return tracks.flatMap((track, i) => {
    const counted = density.tracks[i];
    if (!counted) return [];
    let quietNs = 0n;
    let quietCount = 0;
    for (const gap of counted.gaps) {
      const from = gap.fromNs > fromNs ? gap.fromNs : fromNs;
      const to = gap.toNs < toNs ? gap.toNs : toNs;
      if (to <= from) continue;
      quietNs += to - from;
      quietCount += 1;
    }
    const level = counted.levels?.[0] ?? 0;
    return [
      {
        topic: track.topic,
        schema: track.schema,
        count: counted.total,
        rate: seconds > 0 ? `${(counted.total / seconds).toFixed(1)} Hz` : "",
        quiet:
          quietCount === 0
            ? ""
            : `quiet ${times(quietCount)}, ${(Number(quietNs) / 1e9).toFixed(3)} s in all`,
        worst: LEVELS[level] ?? "",
      },
    ];
  });
}
