"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { DataLink, Episode, EpisodePage } from "@/lib/datalink/client";
import {
  episodeBars,
  episodesKey,
  episodeTitle,
} from "@/lib/workbench/episodes";
import { FOCUS } from "../ui/styles";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  /** Changes whenever an episode is marked, named, deleted, begun or ended. */
  version: string;
  /** The number of the episode gone to, which is drawn as selected. */
  selected: number | null;
  /** Goes to an episode. `keyboard` is true when it was not the pointer. */
  onPick: (episode: Episode, keyboard: boolean) => void;
  onError: (message: string) => void;
}

/** How often episodes are asked for again while the plots follow new data. */
const LIVE_EVERY_MS = 1_000;
/**
 * How often they are asked for again while the plots stay put, so one an agent marks
 * shows up without the window moving.
 */
const STILL_EVERY_MS = 2_000;
/** The narrowest an episode is drawn, so a short one can still be seen and pressed. */
const NARROWEST_PX = 3;

/**
 * The episodes over the stretch of time the plots show, as bars along the top of the
 * time axis, each as long as its episode. Pressing one goes to it. The one begun and
 * not yet ended is indigo, like everything live, and grows as time passes.
 *
 * Which episodes there are is React's; where each lies is written straight into the
 * page as the window moves, like the traces above.
 */
export function EpisodeMarks({
  link,
  windowRef,
  version,
  selected,
  onPick,
  onError,
}: Props) {
  const [page, setPage] = useState<EpisodePage | null>(null);
  const strip = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let current = true;
    let asking = false;
    let asked = "";
    const check = () => {
      const window = windowRef.current;
      if (!window || asking) return;
      const key = window.following
        ? `live|${Math.floor(Date.now() / LIVE_EVERY_MS)}|${version}`
        : `${window.t0Ns}|${window.t1Ns}|${Math.floor(Date.now() / STILL_EVERY_MS)}|${version}`;
      if (key === asked) return;
      asked = key;
      asking = true;
      link
        .episodes({ t0Ns: window.t0Ns, t1Ns: window.t1Ns })
        .then((next) => {
          if (!current) return;
          setPage((shown) =>
            shown && episodesKey(shown) === episodesKey(next) ? shown : next,
          );
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    check();
    const timer = setInterval(check, 100);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, windowRef, version, onError]);

  // Places each bar over the window on screen, every frame it has moved.
  useEffect(() => {
    if (!page) return;
    let placed = "";
    let animation = requestAnimationFrame(function place() {
      animation = requestAnimationFrame(place);
      const window = windowRef.current;
      const element = strip.current;
      if (!window || !element) return;
      const width = element.clientWidth;
      const key = `${window.t0Ns}|${window.t1Ns}|${width}`;
      if (key === placed) return;
      placed = key;
      const bars = new Map(
        episodeBars(page.episodes, page.open, window.t0Ns, window.t1Ns).map(
          (bar) => [String(bar.episode), bar],
        ),
      );
      for (const child of element.children) {
        const mark = child as HTMLElement;
        const bar = bars.get(mark.dataset.episode ?? "");
        mark.hidden = bar === undefined;
        if (!bar) continue;
        mark.style.transform = `translateX(${bar.left * width}px)`;
        mark.style.width = `${Math.max(bar.width * width, NARROWEST_PX)}px`;
      }
    });
    return () => cancelAnimationFrame(animation);
  }, [page, windowRef]);

  if (!page || (page.episodes.length === 0 && !page.open)) return null;

  return (
    <div
      ref={strip}
      data-testid="episode-marks"
      className="pointer-events-none absolute inset-x-0 top-0 h-1"
    >
      {page.episodes.map((episode) => (
        <button
          key={episode.episode}
          type="button"
          hidden
          data-episode={episode.episode}
          data-selected={episode.episode === selected}
          aria-label={`Go to ${episode.name}`}
          title={episodeTitle(episode)}
          // A click with no detail came from Enter or Space, not the pointer.
          onClick={(event) => onPick(episode, event.detail === 0)}
          className={clsx(
            // A taller place to press than the bar itself.
            "pointer-events-auto absolute top-0 left-0 h-1 rounded-full before:absolute before:-inset-x-1 before:-top-1 before:-bottom-3",
            episode.episode === selected
              ? "bg-indigo-500"
              : "bg-zinc-300 hover:bg-zinc-500",
            FOCUS,
          )}
        />
      ))}
      {page.open && (
        <span
          hidden
          data-episode={page.open.episode}
          data-open
          title={`${page.open.name}, still open`}
          className="pointer-events-auto absolute top-0 left-0 h-1 rounded-full bg-indigo-500"
        />
      )}
    </div>
  );
}
