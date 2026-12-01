"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { Episode } from "@/lib/datalink/client";
import { LONGEST_NOTE, markedByWords } from "@/lib/workbench/episodes";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { AskSparkleIcon } from "../icons/ask-sparkle";
import { ArrowDown1Icon } from "../icons/bulk/arrow-down-1";
import { ArrowUp1Icon } from "../icons/bulk/arrow-up-1";
import { FlagIcon } from "../icons/bulk/flag";
import { TrashIcon } from "../icons/bulk/trash";
import { XIcon } from "../icons/bulk/x";
import type { PanelMotion } from "../ui/side-panel";
import { HAIRLINE, ICON_BUTTON, NUMBER, PILL_BUTTON } from "../ui/styles";
import { type MeasuredRow, sharedCount } from "./readout";

/** One signal in the measurement, with what it did or null while that is being read. */
export interface MeasuredSignal {
  name: string;
  /** Which of the series colours it has in its plot. */
  slot: number;
  row: MeasuredRow | null;
}

/** Keeping the stretch measured as an episode, to come back to. */
export interface EpisodeControls {
  /** The episode this stretch is, once it is marked. */
  marked: Pick<Episode, "episode" | "name" | "note" | "by"> | null;
  /** Why marking, naming, noting or deleting it failed, when it did. */
  problem: string | null;
  onMark: () => void;
  onRename: (name: string) => void;
  onNote: (note: string) => void;
  onDelete: () => void;
}

interface Props {
  /** Times of day of the two ends, already written out. */
  start: string;
  end: string;
  duration: string;
  signals: MeasuredSignal[];
  /** Absent where a stretch cannot be marked, as on the demo robot. */
  episode?: EpisodeControls;
  /** Ends the measurement; the panel slides away unless it was the keyboard. */
  onClose: (motion: PanelMotion) => void;
  /** Hands the stretch, with what each signal did, to the assistant to ask about. */
  onAsk?: () => void;
}

/** An arrow between two numbers. The mono face has none, so it is set in the text face. */
const Arrow = () => (
  <span aria-hidden className="px-1 font-sans text-zinc-300">
    →
  </span>
);

const BADGE = {
  up: "bg-emerald-50 text-emerald-700",
  down: "bg-red-50 text-red-700",
  flat: "bg-zinc-100 text-zinc-600",
};

/**
 * How much a signal changed, tinted by which way it went: green up, red down, grey
 * unchanged. The arrow says the same as the colour, so nobody needs to tell red from
 * green to read it.
 */
function ChangeBadge({
  change,
  direction,
}: {
  change: string;
  direction: MeasuredRow["direction"];
}) {
  const Arrow =
    direction === "up"
      ? ArrowUp1Icon
      : direction === "down"
        ? ArrowDown1Icon
        : null;
  return (
    <p
      data-testid="change-badge"
      data-direction={direction ?? ""}
      className={`flex shrink-0 items-center gap-0.5 rounded-md py-0.5 pr-1.5 text-[13px] ${Arrow ? "pl-1" : "pl-1.5"} ${BADGE[direction ?? "flat"]}`}
    >
      <span className="sr-only">Change </span>
      {Arrow && <Arrow className="size-3.5" />}
      <span data-field="change" className={NUMBER}>
        {change}
      </span>
    </p>
  );
}

/**
 * An episode's name, to change in place: Enter or leaving the field keeps what was
 * typed, Escape puts back what it was.
 */
function EpisodeName({
  episode,
  onRename,
}: {
  /** A fresh object each time the engine answers, even with the same name. */
  episode: { name: string };
  onRename: (name: string) => void;
}) {
  const name = episode.name;
  const [draft, setDraft] = useState(name);
  const field = useRef<HTMLInputElement>(null);
  // The engine has the last word on a name: it trims it, and names an empty one,
  // which may leave the name as it was while the field says otherwise. Not while the
  // name is being written, though: the answer to the note's save says nothing of it.
  useEffect(() => {
    if (document.activeElement !== field.current) setDraft(episode.name);
  }, [episode]);
  const keep = () => {
    if (draft.trim() !== name) onRename(draft);
    else setDraft(name);
  };
  return (
    <input
      ref={field}
      aria-label="Name of the episode"
      autoComplete="off"
      spellCheck={false}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={keep}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
        if (event.key === "Escape") {
          // Not the measurement's Escape: this one only gives the name back.
          event.preventDefault();
          setDraft(name);
        }
      }}
      className="h-7 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2 text-[13px] text-zinc-900 outline-none focus-visible:ring-2 focus-visible:ring-indigo-300"
    />
  );
}

/**
 * An episode's note, to write or change in place: leaving the field keeps what was
 * written, and so does ⌘Return; Return starts a new line, and Escape puts back what it
 * was.
 */
function EpisodeNote({
  episode,
  onNote,
}: {
  /** A fresh object each time the engine answers, even with the same note. */
  episode: { note: string };
  onNote: (note: string) => void;
}) {
  const note = episode.note;
  const [draft, setDraft] = useState(note);
  const field = useRef<HTMLTextAreaElement>(null);
  // The engine trims a note, so what it kept is shown once it answers; but not over a
  // note being written, which the answer to the name's save would empty.
  useEffect(() => {
    if (document.activeElement !== field.current) setDraft(episode.note);
  }, [episode]);
  const keep = () => {
    if (draft.trim() !== note) onNote(draft);
    else setDraft(note);
  };
  return (
    <textarea
      ref={field}
      aria-label="Note on the episode"
      placeholder="What happened"
      rows={3}
      maxLength={LONGEST_NOTE}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={keep}
      onKeyDown={(event) => {
        if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
          event.preventDefault();
          event.currentTarget.blur();
        }
        if (event.key === "Escape") {
          // Not the measurement's Escape: this one only gives the note back.
          event.preventDefault();
          setDraft(note);
        }
      }}
      className="max-h-40 w-full resize-none rounded-lg bg-zinc-100 px-2 py-1.5 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400 focus-visible:ring-2 focus-visible:ring-indigo-300"
    />
  );
}

/**
 * What happened between the two ends of a measurement.
 *
 * Ordered by what is read first: how long it lasted, then for each signal how much
 * it changed, then where it started and ended, then its extremes and mean. Sizes and
 * greys carry that order, so nothing needs a box or a rule around it.
 *
 * A stretch worth coming back to is marked as an episode from here, and an episode
 * gone to is named and deleted here.
 */
export function MeasurePanel({
  start,
  end,
  duration,
  signals,
  episode,
  onClose,
  onAsk,
}: Props) {
  const shared = sharedCount(signals.map((signal) => signal.row));
  // The unit is a word, not a digit, so it is set smaller in the text face.
  const unitAt = duration.lastIndexOf(" ");
  return (
    <section
      aria-label="Measurement"
      className="flex h-full flex-col border-l border-zinc-100"
    >
      <header className="flex items-center justify-between pt-3 pr-3 pl-5">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Measurement
        </h2>
        <button
          type="button"
          aria-label="End measurement"
          title="End measurement (Esc)"
          // A click with no detail came from Enter or Space, not the pointer.
          onClick={(event) => onClose(event.detail === 0 ? "instant" : "slide")}
          className={ICON_BUTTON}
        >
          <XIcon className="size-4" />
        </button>
      </header>

      <div className="px-5 pt-2 pb-6">
        <p
          data-testid="measure-duration"
          className={`text-2xl font-medium text-zinc-900 ${NUMBER}`}
        >
          {duration.slice(0, unitAt)}
          <span className="font-sans text-base tracking-tight text-zinc-400">
            {duration.slice(unitAt)}
          </span>
        </p>
        <p className={`mt-1 text-xs text-zinc-500 ${NUMBER}`}>
          {start}
          <Arrow />
          {end}
        </p>
        {shared && (
          <p
            data-testid="shared-count"
            className={`text-xs text-zinc-400 ${NUMBER}`}
          >
            {shared} samples
          </p>
        )}
        {(episode || onAsk) && (
          <div className="mt-4 flex flex-wrap items-center gap-1.5">
            {onAsk && (
              <button
                type="button"
                data-testid="measure-ask"
                title="Ask the assistant about this stretch, with what each signal did over it"
                onClick={onAsk}
                className={clsx(
                  PILL_BUTTON,
                  HAIRLINE,
                  "gap-1.5 pr-3 pl-2.5 text-zinc-700 hover:bg-zinc-50",
                )}
              >
                <AskSparkleIcon className="size-3.5 text-zinc-400" />
                Ask the assistant
              </button>
            )}
            {!episode ? null : episode.marked ? (
              <>
                <EpisodeName
                  key={episode.marked.episode}
                  episode={episode.marked}
                  onRename={episode.onRename}
                />
                <button
                  type="button"
                  aria-label="Delete episode"
                  title="Delete episode. What was recorded stays."
                  onClick={episode.onDelete}
                  className={ICON_BUTTON}
                >
                  <TrashIcon className="size-4" />
                </button>
              </>
            ) : (
              <button
                type="button"
                title="Keep this stretch under a name, to come back to"
                onClick={episode.onMark}
                className={clsx(
                  PILL_BUTTON,
                  HAIRLINE,
                  "gap-1.5 pr-3 pl-2.5 text-zinc-700 hover:bg-zinc-50",
                )}
              >
                <FlagIcon className="size-3.5 text-zinc-400" />
                Mark episode
              </button>
            )}
          </div>
        )}
        {episode?.marked && (
          <div className="mt-1.5 grid gap-1.5">
            <EpisodeNote
              key={episode.marked.episode}
              episode={episode.marked}
              onNote={episode.onNote}
            />
            {markedByWords(episode.marked) && (
              <p data-testid="episode-by" className="text-xs text-zinc-400">
                {markedByWords(episode.marked)}
              </p>
            )}
          </div>
        )}
        {episode?.problem && (
          <p role="alert" className="mt-2 text-xs text-red-600">
            {episode.problem}
          </p>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-5 pb-6">
        {signals.map((signal) => (
          <article
            key={signal.name}
            data-testid="measured-signal"
            data-signal={signal.name}
          >
            <div className="flex items-center justify-between gap-3">
              <h3 className="flex min-w-0 items-center gap-1.5 text-[13px] tracking-tight text-zinc-600">
                <span
                  aria-hidden
                  className="size-2 shrink-0 rounded-full"
                  style={{ backgroundColor: SERIES_COLORS[signal.slot] }}
                />
                <span className="truncate">{signal.name}</span>
              </h3>
              {signal.row?.change && (
                <ChangeBadge
                  change={signal.row.change}
                  direction={signal.row.direction}
                />
              )}
            </div>

            <p
              className={`mt-0.5 flex justify-between pl-3.5 text-xs text-zinc-500 ${NUMBER}`}
            >
              <span>
                <span className="sr-only">From </span>
                <span data-field="start">{signal.row?.start}</span>
                <Arrow />
                <span data-field="end">{signal.row?.end}</span>
              </span>
              {!shared && signal.row && (
                <span className="text-zinc-400">
                  <span data-field="count">{signal.row.count}</span> samples
                </span>
              )}
            </p>

            <dl className="mt-3 grid grid-cols-3 gap-x-2 pl-3.5">
              {(
                [
                  ["min", "Min"],
                  ["max", "Max"],
                  ["mean", "Mean"],
                ] as const
              ).map(([field, label]) => (
                <div key={field} className="min-w-0">
                  <dt className="text-[11px] text-zinc-400">{label}</dt>
                  <dd
                    data-field={field}
                    className={`text-[11px] text-zinc-700 ${NUMBER}`}
                  >
                    {signal.row?.[field]}
                  </dd>
                </div>
              ))}
            </dl>
          </article>
        ))}
      </div>
    </section>
  );
}
