/**
 * The range handed to the assistant: its exact ends and what each topic did over it,
 * from the timeline processor's counts of that stretch as one column
 * (`{"what": "density", "columns": 1}`), so a question about it is answered from the
 * robot's numbers. The same for a recording and a live source: what a live source's
 * timeline holds is counted as a recording's is.
 */

import {
  clockText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "@/lib/live/playback-time";
import type { Slice, SliceTrack } from "@/lib/workbench/assistant-slice";
import { type Density, readDensity } from "./density";
import { readListing, type TrackInfo } from "./listing";
import type { RangeNs } from "./range";

/** The most topics the assistant is told about; the rest are left out. */
export const MOST_TRACKS = 200;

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

/** A recording's ends, or null for a live source. */
export interface Recorded {
  startNs: bigint;
  endNs: bigint;
}

/**
 * The range's ends as the person reads them: into a recording as the playback bar
 * writes it, with the time of day where its times are clock times; a live source's as
 * times of day.
 */
export function rangeEnds(
  range: RangeNs,
  recorded: Recorded | null,
): { from: string; to: string } {
  if (!recorded)
    return { from: clockText(range.fromNs), to: clockText(range.toNs) };
  const shape = elapsedShape(recorded.endNs - recorded.startNs);
  const clocked = isClockTime(recorded.startNs);
  const text = (ns: bigint) => {
    const into = elapsedText(ns - recorded.startNs, shape);
    return clocked ? `${into} · ${clockText(ns)}` : into;
  };
  return { from: text(range.fromNs), to: text(range.toNs) };
}

/** A range's length, in seconds to the millisecond. */
export function rangeLength(range: RangeNs): string {
  return `${(Number((range.toNs - range.fromNs) / 1_000_000n) / 1000).toFixed(3)} s`;
}

/**
 * The slice the assistant is handed for `range` of `source`: the timeline processor is
 * asked for the source's topics, then for each one's count over exactly the range.
 */
export async function sliceOfRange(
  /** A question to a processor, as `PanelData.ask` puts it. */
  ask: (processor: string, body: unknown) => Promise<unknown>,
  range: RangeNs,
  source: string,
  recorded: Recorded | null,
): Promise<Slice> {
  const listed = await ask("timeline", { what: "tracks" });
  if (listed instanceof ArrayBuffer)
    throw new Error("The timeline sent bytes where it lists its topics");
  const counted = readListing(listed).tracks.slice(0, MOST_TRACKS);
  let tracks: SliceTrack[] = [];
  if (counted.length > 0) {
    const body = await ask("timeline", {
      what: "density",
      from_ns: range.fromNs.toString(),
      to_ns: range.toNs.toString(),
      columns: 1,
      topics: counted.map((t) => t.topic),
    });
    if (!(body instanceof ArrayBuffer))
      throw new Error("The timeline did not count the range's messages");
    tracks = sliceTracks(counted, readDensity(body), range.fromNs, range.toNs);
  }
  return {
    source,
    t0Ns: range.fromNs,
    t1Ns: range.toNs,
    ...rangeEnds(range, recorded),
    duration: rangeLength(range),
    readings: [],
    tracks,
  };
}
