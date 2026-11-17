"use client";

import { clsx } from "clsx";
import type { OpenEpisode } from "@/lib/datalink/client";
import { PILL_BUTTON } from "../ui/styles";

/**
 * Shows in the header only while an episode is open, so the one press that ends it is
 * always in reach; beginning one is asked for from the command palette. Says why if
 * beginning or ending one failed.
 */
export function EpisodeStatus({
  open,
  problem,
  onEnd,
}: {
  open: OpenEpisode | null;
  problem: string | null;
  onEnd: () => void;
}) {
  return (
    <>
      {open && (
        <button
          type="button"
          onClick={onEnd}
          title={`End ${open.name}`}
          className={clsx(
            PILL_BUTTON,
            "gap-1.5 bg-indigo-50 px-3 text-indigo-600 hover:bg-indigo-100",
          )}
        >
          <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
          End episode
        </button>
      )}
      {problem && (
        <span role="alert" className="truncate text-xs text-red-600">
          {problem}
        </span>
      )}
    </>
  );
}
