import type { LogLevel } from "@/lib/datalink/client";

/**
 * How each level of a log entry looks, the same everywhere an entry or its mark is
 * shown. Red is an error and amber a warning, the two that ask to be read; info is a
 * quiet blue and debug grey, so they step back.
 */
export const LEVEL_LOOK: Record<
  LogLevel,
  {
    /** The badge naming the level. */
    badge: string;
    /** The entry's message. */
    message: string;
    /** The entry's whole row: an edge for the levels that ask to be read. */
    row: string;
    /** Its mark on the strip above the log, and its dot beside a filter. */
    mark: string;
  }
> = {
  error: {
    badge: "bg-red-50 text-red-700 ring-red-600/15",
    message: "text-red-700",
    row: "bg-red-50/40 shadow-[inset_2px_0_0_var(--color-red-500)]",
    mark: "bg-red-500",
  },
  warn: {
    badge: "bg-amber-50 text-amber-800 ring-amber-600/20",
    message: "text-amber-900",
    row: "shadow-[inset_2px_0_0_var(--color-amber-400)]",
    mark: "bg-amber-400",
  },
  info: {
    badge: "bg-sky-50/70 text-sky-600 ring-sky-500/10",
    message: "text-zinc-900",
    row: "",
    mark: "bg-sky-300",
  },
  debug: {
    badge: "bg-zinc-100 text-zinc-500 ring-zinc-500/10",
    message: "text-zinc-500",
    row: "",
    mark: "bg-zinc-200",
  },
};

/**
 * Each level's tick on the timeline's canvas, which takes colours rather than classes:
 * the marks' colours above (red-500, amber-400, sky-300), but debug a step darker
 * (zinc-300), as a tick sits on a track's grey ground where zinc-200 would not show.
 */
export const LEVEL_TICK: Record<LogLevel, string> = {
  error: "#ef4444",
  warn: "#fbbf24",
  info: "#7dd3fc",
  debug: "#d4d4d8",
};
