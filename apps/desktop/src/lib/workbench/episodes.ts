/**
 * Rules for showing episodes: where each falls across the stretch of time on screen,
 * and the words for when it began and how long it ran. Kept free of React so they can
 * be tested.
 */

import type { Episode, OpenEpisode } from "@/lib/datalink/client";
import { durationText } from "./recordings";

const NS_PER_S = 1_000_000_000n;

/** An episode as it lies across the window shown. */
export interface EpisodeBar {
  /** The episode's number; an open one has the number it will get. */
  episode: number;
  name: string;
  /** Where it starts and how wide it is, as shares of the window, cut off at its edges. */
  left: number;
  width: number;
  /** True for the one begun and not yet ended. */
  open: boolean;
  /** Its own times, not cut off. An open one ends, so far, at the window's end. */
  t0Ns: bigint;
  t1Ns: bigint;
}

/**
 * Where each episode with any part in `t0Ns`..`t1Ns` lies across that window. The
 * open one runs to the window's end: while the plots follow new data that is now.
 */
export function episodeBars(
  episodes: readonly Episode[],
  open: OpenEpisode | null,
  t0Ns: bigint,
  t1Ns: bigint,
): EpisodeBar[] {
  const span = Number(t1Ns - t0Ns);
  if (span <= 0) return [];
  const place = (from: bigint, to: bigint) => {
    const start = from < t0Ns ? t0Ns : from;
    const end = to > t1Ns ? t1Ns : to;
    return {
      left: Number(start - t0Ns) / span,
      width: Number(end - start) / span,
    };
  };
  const bars: EpisodeBar[] = episodes
    .filter((e) => e.t0Ns <= t1Ns && e.t1Ns >= t0Ns)
    .map((e) => ({
      episode: e.episode,
      name: e.name,
      ...place(e.t0Ns, e.t1Ns),
      open: false,
      t0Ns: e.t0Ns,
      t1Ns: e.t1Ns,
    }));
  if (open && open.startedNs <= t1Ns) {
    bars.push({
      episode: open.episode,
      name: open.name,
      ...place(open.startedNs, t1Ns),
      open: true,
      t0Ns: open.startedNs,
      t1Ns,
    });
  }
  return bars;
}

/**
 * What a page of episodes shows; two pages with equal keys need no new render. Asked
 * for again every second while the plots follow new data, it rarely changes.
 */
export function episodesKey(page: {
  episodes: readonly Episode[];
  open: OpenEpisode | null;
}): string {
  return JSON.stringify([
    page.episodes.map((e) => [
      e.episode,
      e.name,
      `${e.t0Ns}`,
      `${e.t1Ns}`,
      e.note,
      e.by,
    ]),
    page.open && [page.open.episode, page.open.name, `${page.open.startedNs}`],
  ]);
}

/**
 * How long an episode ran: `350 ms`, `4.3 s`, `4 min 05 s`. Finer than a recording's
 * length, since an episode is often a second or two.
 */
export function lengthText(ns: bigint): string {
  if (ns < NS_PER_S) return `${Math.round(Number(ns) / 1e6)} ms`;
  if (ns < 60n * NS_PER_S) return `${(Number(ns) / 1e9).toFixed(1)} s`;
  return durationText(ns);
}

/** The line beside an episode's name: when it began, to the second, and how long it ran. */
export function episodeDetail(
  episode: Pick<Episode, "t0Ns" | "t1Ns">,
  timeZone?: string,
): string {
  const parts = new Intl.DateTimeFormat("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
    timeZone,
  }).formatToParts(new Date(Number(episode.t0Ns / 1_000_000n)));
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((p) => p.type === type)?.value ?? "";
  const began = `${part("hour")}:${part("minute")}:${part("second")}`;
  return `${began} · ${lengthText(episode.t1Ns - episode.t0Ns)}`;
}

/** Who marks an episode from this window. */
export const OPERATOR = "operator";

/** The longest note the engine keeps, in characters (`LONGEST_NOTE` in the recorder). */
export const LONGEST_NOTE = 2_000;

/**
 * Who marked an episode, when it was not the person at this computer: `Marked by
 * Claude Code`. Null for their own, which needs no saying.
 */
export function markedByWords(episode: Pick<Episode, "by">): string | null {
  return episode.by === OPERATOR ? null : `Marked by ${episode.by}`;
}

/**
 * What pointing at an episode's bar says: its name, when and how long, who marked it
 * if an agent did, and its note below.
 */
export function episodeTitle(episode: Episode, timeZone?: string): string {
  const by = markedByWords(episode);
  const line = [episode.name, episodeDetail(episode, timeZone), by]
    .filter((part) => part !== null)
    .join(" · ");
  return episode.note ? `${line}\n${episode.note}` : line;
}

/** How many episodes, in words: `1 episode`, `12 episodes`. */
export function episodeCountWords(count: number): string {
  return count === 1 ? "1 episode" : `${count} episodes`;
}
