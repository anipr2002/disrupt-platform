"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useMemo, useState } from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import {
  type ComparedRecording,
  offsetAligning,
  offsetText,
} from "@/lib/live/compare";
import { chooseRecordings, inDesktop } from "@/lib/live/open-files";
import {
  parseRecentBridges,
  RECENT_BRIDGES_KEY,
  sourceTitle,
} from "@/lib/live/recent-bridges";
import { eventLabel, type TimelineEvent } from "@/lib/timeline/events";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";

const POPUP = `w-[26rem] origin-(--transform-origin) rounded-2xl bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const PRIMARY = `h-7 shrink-0 rounded-full bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-60 ${PRESS} ${FOCUS}`;
const QUIET = `h-7 shrink-0 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`;

/** Paths typed, one per line, as a list. */
const pathsOf = (text: string) =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);

/**
 * Comparing recordings, from the page's bar while a recording is open: another opened
 * beside it in slot B, from the recordings opened before or by path; and once compared,
 * how they line up (their starts, or an event chosen in each), whether their tracks
 * interleave or sit in a group each, and letting the second go. Sliding B by hand is done
 * on the timeline, by dragging its tracks.
 *
 * Here rather than on the home screen: a comparison is always against the recording
 * already open, so it is summoned from that recording's page, one press from where the
 * person is looking, and the home screen stays the list of sources to open.
 */
export function ComparePopover({
  paths,
  compared,
  events,
  interleaved,
  onCompare,
  onSlide,
  onInterleaved,
  onStop,
  open,
  onOpenChange,
}: {
  /** The recording open, which another is compared with. */
  paths: readonly string[];
  compared: readonly ComparedRecording[];
  /** Both recordings' events, B's in slot B. */
  events: readonly TimelineEvent[];
  interleaved: boolean;
  /** Opens `others` compared with the recording open; rejects saying why it cannot. */
  onCompare: (others: string[]) => Promise<void>;
  /** Slides B to start `offsetNs` after the first's start. */
  onSlide: (offsetNs: bigint) => void;
  onInterleaved: (interleaved: boolean) => void;
  onStop: () => void;
  /** Whether it is open: kept by the page, so its menu can open it too. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const other = compared[0] ?? null;
  return (
    <Popover.Root open={open} onOpenChange={(next) => onOpenChange(next)}>
      <Popover.Trigger
        data-testid="compare"
        data-compared={other ? other.slot : ""}
        className={clsx(
          PILL_BUTTON,
          "min-w-0 gap-1.5 px-2.5",
          open || other
            ? "bg-zinc-100 text-zinc-900"
            : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
        )}
      >
        {other ? (
          <>
            <SlotBadge slot={other.slot} />
            <span className="max-w-40 truncate">
              {sourceTitle("files", other.paths.join("\n"))}
            </span>
            <span
              data-testid="compare-offset"
              className={`text-xs text-zinc-500 ${NUMBER}`}
            >
              {offsetText(other.offsetNs)}
            </span>
          </>
        ) : (
          "Compare"
        )}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="end"
          sideOffset={6}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup data-testid="compare-popup" className={POPUP}>
            {other ? (
              <Compared
                other={other}
                events={events}
                interleaved={interleaved}
                onSlide={onSlide}
                onInterleaved={onInterleaved}
                onStop={() => {
                  onOpenChange(false);
                  onStop();
                }}
              />
            ) : (
              <OpenAnother
                paths={paths}
                onCompare={(others) =>
                  onCompare(others).then(() => onOpenChange(false))
                }
              />
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A slot's letter, as the legend of a Plot and the timeline's rows show it. */
export function SlotBadge({ slot }: { slot: string }) {
  return (
    <span className="grid h-4 min-w-4 shrink-0 place-items-center rounded bg-zinc-200/70 px-1 text-[10px] font-medium text-zinc-700">
      {slot}
    </span>
  );
}

/** Another recording to open beside this one: one opened before, or by path. */
function OpenAnother({
  paths,
  onCompare,
}: {
  paths: readonly string[];
  onCompare: (others: string[]) => Promise<void>;
}) {
  const [typed, setTyped] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const desktop = inDesktop();
  const recent = useMemo(() => {
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(RECENT_BRIDGES_KEY);
    } catch {
      // Nothing kept: there is nothing to offer.
    }
    const open = paths.join("\n");
    return parseRecentBridges(saved)
      .filter((r) => r.kind === "files" && r.url !== open)
      .slice(0, 6);
  }, [paths]);
  const compare = (others: string[]) => {
    if (others.length === 0) return;
    setOpening(true);
    setProblem(null);
    onCompare(others)
      .catch((error: unknown) =>
        setProblem(error instanceof Error ? error.message : String(error)),
      )
      .finally(() => setOpening(false));
  };
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        compare(pathsOf(typed));
      }}
    >
      <Popover.Title className="font-medium tracking-tighter">
        Compare with another recording
      </Popover.Title>
      <p className="mt-1 text-xs text-pretty text-zinc-500">
        It opens in slot B, starting where this one starts, under one playhead.
        Plots draw each path from both.
      </p>
      {recent.length > 0 && (
        <ul className="mt-2.5 -mx-1 flex flex-col">
          {recent.map((r) => (
            <li key={r.url}>
              <button
                type="button"
                data-testid="compare-recent"
                disabled={opening}
                title={r.url}
                onClick={() => compare(r.url.split("\n"))}
                className={`flex h-8 w-full items-center gap-2 rounded-xl px-2 text-left hover:bg-zinc-100 ${FOCUS}`}
              >
                <span className="min-w-0 flex-1 truncate">
                  {sourceTitle("files", r.url)}
                </span>
                <span className={`shrink-0 text-xs text-zinc-400 ${NUMBER}`}>
                  {r.topics} topics
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="mt-2.5 flex items-start gap-2">
        <textarea
          data-testid="compare-paths"
          aria-label="Files or URLs to compare"
          value={typed}
          rows={1}
          placeholder="/data/run-2.mcap"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey) {
              event.preventDefault();
              event.currentTarget.form?.requestSubmit();
            }
          }}
          className={`h-8 min-w-0 flex-1 resize-none rounded-2xl bg-zinc-100 px-3 py-1.5 leading-5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
        {desktop && (
          <button
            type="button"
            disabled={opening}
            onClick={() => {
              chooseRecordings()
                .then(compare)
                .catch(() => {});
            }}
            className={`${QUIET} h-8 bg-zinc-100`}
          >
            Choose files
          </button>
        )}
        <button
          type="submit"
          data-testid="compare-open"
          disabled={opening}
          className={`${PRIMARY} h-8`}
        >
          {opening ? "Opening" : "Compare"}
        </button>
      </div>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}
    </form>
  );
}

/** How the recording compared lines up, how its tracks show, and letting it go. */
function Compared({
  other,
  events,
  interleaved,
  onSlide,
  onInterleaved,
  onStop,
}: {
  other: ComparedRecording;
  events: readonly TimelineEvent[];
  interleaved: boolean;
  onSlide: (offsetNs: bigint) => void;
  onInterleaved: (interleaved: boolean) => void;
  onStop: () => void;
}) {
  const firsts = events.filter((e) => !e.slot);
  const seconds = events.filter((e) => e.slot === other.slot);
  // The first pair with one name, so a run marked the same way lines up in one press.
  const pair = useMemo(() => {
    for (const a of firsts) {
      const b = seconds.find((e) => eventLabel(e) === eventLabel(a));
      if (b) return [a.id, b.id] as const;
    }
    return [firsts[0]?.id ?? null, seconds[0]?.id ?? null] as const;
  }, [firsts, seconds]);
  const [first, setFirst] = useState<string | null>(pair[0]);
  const [second, setSecond] = useState<string | null>(pair[1]);
  const a = firsts.find((e) => e.id === first);
  const b = seconds.find((e) => e.id === second);
  return (
    <div>
      <div className="flex items-center gap-2">
        <SlotBadge slot={other.slot} />
        <Popover.Title className="min-w-0 truncate font-medium tracking-tighter">
          {sourceTitle("files", other.paths.join("\n"))}
        </Popover.Title>
        <span className={`ml-auto shrink-0 text-xs text-zinc-500 ${NUMBER}`}>
          {offsetText(other.offsetNs)} from the start
        </span>
      </div>
      <p className="mt-1 text-xs text-pretty text-zinc-500">
        Drag its tracks on the timeline to slide it.
      </p>

      <p className="mt-3 text-xs text-zinc-500">Line them up by</p>
      <div className="mt-1.5 flex items-center gap-2">
        <button
          type="button"
          data-testid="compare-align-starts"
          onClick={() => onSlide(0n)}
          className={`${QUIET} bg-zinc-100 text-zinc-700`}
        >
          Their starts
        </button>
      </div>
      <div className="mt-1.5 flex items-center gap-1.5">
        <EventChoice
          testId="compare-event-a"
          label="An event of the first"
          events={firsts}
          value={first}
          onChange={setFirst}
        />
        <EventChoice
          testId="compare-event-b"
          label={`An event of ${other.slot}`}
          events={seconds}
          value={second}
          onChange={setSecond}
        />
        <button
          type="button"
          data-testid="compare-align-events"
          disabled={!a || !b}
          onClick={() => {
            if (a && b)
              onSlide(offsetAligning(other.offsetNs, a.startNs, b.startNs));
          }}
          className={`${QUIET} bg-zinc-100 text-zinc-700 disabled:opacity-40`}
        >
          Line up
        </button>
      </div>

      <p className="mt-3 text-xs text-zinc-500">Tracks</p>
      <div
        role="radiogroup"
        aria-label="Tracks"
        className="relative isolate mt-1.5 grid grid-cols-2 gap-0.5 rounded-full bg-zinc-100 p-0.5"
      >
        <SlidingThumb on={interleaved} />
        {(
          [
            [true, "Interleaved"],
            [false, "A group each"],
          ] as const
        ).map(([value, words]) => (
          // biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons
          <button
            key={words}
            type="button"
            role="radio"
            aria-checked={interleaved === value}
            data-testid={value ? "compare-interleaved" : "compare-grouped"}
            onClick={() => onInterleaved(value)}
            className={clsx(
              "h-7 rounded-full px-3 text-[13px] transition-colors duration-150 motion-reduce:transition-none",
              FOCUS,
              interleaved === value
                ? "font-medium text-zinc-900"
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            {words}
          </button>
        ))}
      </div>

      <div className="mt-3 flex justify-end">
        <button
          type="button"
          data-testid="compare-stop"
          onClick={onStop}
          className={QUIET}
        >
          Stop comparing
        </button>
      </div>
    </div>
  );
}

/** An event of one recording, chosen by name and start. */
function EventChoice({
  testId,
  label,
  events,
  value,
  onChange,
}: {
  testId: string;
  label: string;
  events: readonly TimelineEvent[];
  value: string | null;
  onChange: (id: string | null) => void;
}) {
  return (
    <Select
      value={value}
      onValueChange={onChange}
      disabled={events.length === 0}
    >
      <SelectTrigger
        aria-label={label}
        data-testid={testId}
        className="min-w-0 flex-1"
      >
        <SelectValue placeholder="No events">
          {(id: string | null) => {
            const event = events.find((e) => e.id === id);
            return event ? eventLabel(event) : "No events";
          }}
        </SelectValue>
      </SelectTrigger>
      <SelectContent>
        {events.map((event) => (
          <SelectItem key={event.id} value={event.id}>
            {eventLabel(event)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
