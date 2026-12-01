"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useRef } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { Playback } from "@/lib/live/bridge";
import type { SourceSession } from "@/lib/live/panel-data";
import {
  clockText,
  dayText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "@/lib/live/playback-time";
import type { TimelineEvent } from "@/lib/timeline/events";
import { rangeEndKey } from "@/lib/timeline/keys";
import {
  endingAt,
  type RangeNs,
  rangeCopy,
  rangeWords,
  startingAt,
} from "@/lib/timeline/range";
import { ArrowLeft2Icon } from "../icons/bulk/arrow-left-2";
import { ArrowRight2Icon } from "../icons/bulk/arrow-right-2";
import { MoreIcon } from "../icons/bulk/more";
import { PauseIcon } from "../icons/bulk/pause";
import { PlayIcon } from "../icons/bulk/play";
import { RectangleRepeatIcon } from "../icons/bulk/rectangle-repeat";
import { XIcon } from "../icons/bulk/x";
import type { Shown } from "../timeline/timeline-panel";
import type { View } from "../trace-panel/view";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import {
  FLOATING,
  FOCUS,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
  PRESS,
} from "../ui/styles";

/** Foxglove's playback speeds. */
export const SPEEDS = [
  0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 0.8, 1, 2, 3, 5,
] as const;

const MS = 1_000_000n;

/** A speed as the bar shows it: `0.01×`, `1×`. */
const speedText = (speed: number) => `${speed}×`;

/** The next speed up or down Foxglove's steps from `speed`. */
function stepSpeed(speed: number, up: boolean): number {
  if (up)
    return SPEEDS.find((s) => s > speed + 1e-9) ?? SPEEDS[SPEEDS.length - 1];
  return [...SPEEDS].reverse().find((s) => s < speed - 1e-9) ?? SPEEDS[0];
}

/** Whether a key press belongs to something being typed into. */
function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT"
  );
}

/**
 * Playback of files, as Foxglove's bar: play and pause, where the clock is to the
 * millisecond, a track to seek along, the speed and looping. Foxglove's keys: Space
 * plays and pauses, ← and → seek 100 ms (10 ms with Shift, 500 ms with Alt), Shift+↑
 * and Shift+↓ change the speed, Home and End jump to the start and the end. I and O
 * start and end a range at the playhead, as an editor's in and out points.
 *
 * A range is drawn on the track, with its exact start, end and length beside it, and
 * playback is held to it: Play plays it, and Loop loops it. Its menu zooms the tracks
 * to it, copies its times, marks it as an event and exports it to a new MCAP file.
 *
 * The clock is run here between the engine's answers and drawn outside React, every
 * frame; only a change made by a person reaches React.
 */
export function PlaybackBar({
  link,
  session,
  playback,
  viewRef,
  onChanged,
  onError,
  shownRef,
  rangeRef,
  hasRange = false,
  onRange,
  onZoomToRange,
  mac = true,
  events = [],
  eventColor,
  onMarkEvent,
  onExport,
  rangeElementRef,
}: {
  link: DataLink;
  session: SourceSession;
  /** As the engine last said. */
  playback: Playback;
  viewRef: React.RefObject<View>;
  /** Playback changed here; the page asks the engine how it stands. */
  onChanged: () => void;
  onError: (message: string) => void;
  pointerRef: React.RefObject<bigint | null>;
  /** The stretch the timeline shows, drawn on the track, when the timeline is open. */
  shownRef?: React.RefObject<Shown | null>;
  /** The range chosen, read every frame. */
  rangeRef?: React.RefObject<RangeNs | null>;
  /** Whether there is one, so its words and buttons show. */
  hasRange?: boolean;
  /** A range set with I or O, or let go. */
  onRange?: (range: RangeNs | null, settled: boolean) => void;
  /** Shows the range on the timeline's tracks, opening it if need be. */
  onZoomToRange?: () => void;
  /** Whether Command (else Control) is the key held with others. */
  mac?: boolean;
  /** The recording's events, marked above the track as Foxglove marks them. */
  events?: readonly TimelineEvent[];
  eventColor?: (event: TimelineEvent) => string;
  /** Marks an event over the range. */
  onMarkEvent?: () => void;
  /** Opens the export of the range to a new MCAP file. */
  onExport?: () => void;
  /** Set to the range's words and buttons, which the export floats over. */
  rangeElementRef?: React.RefObject<HTMLDivElement | null>;
}) {
  const { startNs, endNs } = playback;
  const length = endNs - startNs;
  const trackRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLDivElement>(null);
  const fillRef = useRef<HTMLDivElement>(null);
  const timeRef = useRef<HTMLSpanElement>(null);
  const clockRef = useRef<HTMLSpanElement>(null);
  const dayRef = useRef<HTMLSpanElement>(null);
  const hoverRef = useRef<HTMLDivElement>(null);
  const hoverTextRef = useRef<HTMLSpanElement>(null);
  const windowRef = useRef<HTMLDivElement>(null);
  const rangeBandRef = useRef<HTMLDivElement>(null);
  const rangeFromRef = useRef<HTMLSpanElement>(null);
  const rangeToRef = useRef<HTMLSpanElement>(null);
  const rangeLengthRef = useRef<HTMLSpanElement>(null);
  // Elapsed time keeps the shape and width of the length, so nothing beside it moves.
  const shape = elapsedShape(length);
  const lengthText = elapsedText(length, shape);
  const clocked = isClockTime(startNs);

  // The plots show the whole recording, as Foxglove's Plot does for a file.
  useEffect(() => {
    if (length <= 0n) return;
    viewRef.current = {
      spanNs: Math.round(Number(length) * 1.02),
      endNs: endNs + length / 100n,
    };
  }, [viewRef, length, endNs]);

  const change = useCallback(
    (asked: {
      playing?: boolean;
      seekNs?: bigint;
      speed?: number;
      looping?: boolean;
    }) => {
      link
        .playback(asked)
        .then(({ playback: next, epoch }) => {
          session.notePlayback(next);
          session.noteEpoch(epoch);
          onChanged();
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        );
    },
    [link, session, onChanged, onError],
  );

  const now = useCallback(
    () => session.playbackNow()?.atNs ?? playback.atNs,
    [session, playback.atNs],
  );

  // The playhead, the fill and the time, every frame.
  useEffect(() => {
    let frame = 0;
    const draw = () => {
      const at = now();
      const done = length > 0n ? Number(at - startNs) / Number(length) : 0;
      const percent = `${Math.min(100, Math.max(0, done * 100))}%`;
      if (headRef.current) headRef.current.style.left = percent;
      if (fillRef.current) fillRef.current.style.width = percent;
      // The stretch the timeline's tracks show, as a band under the playhead.
      const band = windowRef.current;
      const shown = shownRef?.current;
      if (band) {
        if (shown && (shown.from > 0.001 || shown.to < 0.999)) {
          const from = Math.max(0, shown.from) * 100;
          const to = Math.min(1, shown.to) * 100;
          band.hidden = false;
          band.style.left = `${from}%`;
          band.style.width = `${Math.max(0.5, to - from)}%`;
        } else band.hidden = true;
      }
      const put = (element: HTMLElement | null, text: string) => {
        if (element && element.textContent !== text) element.textContent = text;
      };
      // The range, as a band on the track and in words, as it is dragged.
      const range = rangeRef?.current ?? null;
      const rangeBand = rangeBandRef.current;
      if (rangeBand) {
        if (range && length > 0n) {
          const from = Number(range.fromNs - startNs) / Number(length);
          const to = Number(range.toNs - startNs) / Number(length);
          rangeBand.hidden = false;
          rangeBand.style.left = `${from * 100}%`;
          rangeBand.style.width = `${Math.max(0.25, (to - from) * 100)}%`;
        } else rangeBand.hidden = true;
      }
      if (range) {
        const words = rangeWords(range, startNs, shape);
        put(rangeFromRef.current, words.from);
        put(rangeToRef.current, words.to);
        put(rangeLengthRef.current, words.length);
      }
      put(timeRef.current, elapsedText(at - startNs, shape));
      if (clocked) {
        put(clockRef.current, clockText(at));
        put(dayRef.current, dayText(at));
      }
      frame = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(frame);
  }, [now, length, startNs, shape, clocked, shownRef, rangeRef]);

  // Play at the end starts again from the start, as every player does.
  const toggle = useCallback(() => {
    if (!playback.playing && now() >= endNs - MS)
      change({ seekNs: startNs, playing: true });
    else change({ playing: !playback.playing });
  }, [playback.playing, now, endNs, startNs, change]);

  const seekBy = useCallback(
    (ns: bigint) => {
      let next = now() + ns;
      if (next < startNs) next = startNs;
      if (next > endNs) next = endNs;
      change({ seekNs: next });
    },
    [now, startNs, endNs, change],
  );

  // Foxglove's keys.
  const setRangeEnd = useCallback(
    (end: "from" | "to") => {
      if (!onRange) return;
      const at = now();
      const range = rangeRef?.current ?? null;
      onRange(
        end === "from"
          ? startingAt(range, at, startNs, endNs)
          : endingAt(range, at, startNs, endNs),
        true,
      );
    },
    [onRange, now, rangeRef, startNs, endNs],
  );
  const latest = useRef({ playback, change, toggle, seekBy, setRangeEnd });
  latest.current = { playback, change, toggle, seekBy, setRangeEnd };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (typing(event.target) || event.metaKey || event.ctrlKey) return;
      const {
        playback: shown,
        change: ask,
        toggle: play,
        seekBy,
        setRangeEnd,
      } = latest.current;
      const end = rangeEndKey(event);
      if (end) {
        setRangeEnd(end);
        event.preventDefault();
        return;
      }
      const step = event.altKey ? 500n : event.shiftKey ? 10n : 100n;
      switch (event.key) {
        case " ":
          play();
          break;
        case "ArrowLeft":
          seekBy(-step * MS);
          break;
        case "ArrowRight":
          seekBy(step * MS);
          break;
        case "ArrowUp":
          if (!event.shiftKey) return;
          ask({ speed: stepSpeed(shown.speed, true) });
          break;
        case "ArrowDown":
          if (!event.shiftKey) return;
          ask({ speed: stepSpeed(shown.speed, false) });
          break;
        case "Home":
          ask({ seekNs: shown.startNs });
          break;
        case "End":
          ask({ seekNs: shown.endNs });
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Seeking along the track by pointer.
  const seekAt = (clientX: number) => {
    const track = trackRef.current;
    if (!track || length <= 0n) return;
    const box = track.getBoundingClientRect();
    const share = Math.min(1, Math.max(0, (clientX - box.left) / box.width));
    change({ seekNs: startNs + BigInt(Math.round(Number(length) * share)) });
  };

  // Where the pointer is over the track, in elapsed and clock time, drawn outside React.
  const showHover = (clientX: number) => {
    const track = trackRef.current;
    const hover = hoverRef.current;
    if (!track || !hover || length <= 0n) return;
    const box = track.getBoundingClientRect();
    const share = Math.min(1, Math.max(0, (clientX - box.left) / box.width));
    const at = BigInt(Math.round(Number(length) * share));
    hover.style.left = `${share * 100}%`;
    hover.hidden = false;
    if (hoverTextRef.current)
      hoverTextRef.current.textContent = clocked
        ? `${elapsedText(at, shape)} · ${clockText(startNs + at)}`
        : elapsedText(at, shape);
  };
  const hideHover = () => {
    if (hoverRef.current) hoverRef.current.hidden = true;
  };

  return (
    <div
      data-testid="playback-bar"
      data-playing={playback.playing}
      className="@container flex h-11 shrink-0 items-center gap-3 border-t border-zinc-100 px-4"
    >
      <div className="-ml-1.5 flex shrink-0 items-center gap-0.5 [&_button:not([data-testid=play])]:text-zinc-600 [&_button:not([data-testid=play])_path]:opacity-100">
        <button
          type="button"
          data-testid="playback-start"
          aria-label="Jump to start"
          aria-keyshortcuts="Home"
          title="Jump to start (Home)"
          onClick={() => change({ seekNs: startNs })}
          className={`hidden @2xl:grid ${ICON_BUTTON}`}
        >
          <span aria-hidden className="flex items-center">
            <span className="h-2.5 w-[1.5px] rounded-full bg-current" />
            <ArrowLeft2Icon className="-ml-0.5 size-4" />
          </span>
        </button>
        <button
          type="button"
          data-testid="playback-back"
          aria-label="Back 100 ms"
          aria-keyshortcuts="ArrowLeft"
          title="Back 100 ms (←; Shift 10 ms, Alt 500 ms)"
          onClick={() => seekBy(-100n * MS)}
          className={ICON_BUTTON}
        >
          <ArrowLeft2Icon className="size-4" />
        </button>
        <button
          type="button"
          data-testid="play"
          aria-label={playback.playing ? "Pause" : "Play"}
          aria-keyshortcuts="Space"
          title={`${playback.playing ? "Pause" : "Play"} (Space)`}
          onClick={toggle}
          className={`relative grid size-7 place-items-center rounded-full bg-zinc-900 text-white after:absolute after:-inset-1.5 hover:bg-zinc-700 ${PRESS} ${FOCUS}`}
        >
          {playback.playing ? (
            <PauseIcon className="size-3.5 [&_path]:opacity-100" />
          ) : (
            // A triangle looks centred a little right of its box's centre.
            <PlayIcon className="ml-px size-3.5 [&_path]:opacity-100" />
          )}
        </button>
        <button
          type="button"
          data-testid="playback-forward"
          aria-label="Forward 100 ms"
          aria-keyshortcuts="ArrowRight"
          title="Forward 100 ms (→; Shift 10 ms, Alt 500 ms)"
          onClick={() => seekBy(100n * MS)}
          className={ICON_BUTTON}
        >
          <ArrowRight2Icon className="size-4" />
        </button>
      </div>
      <p
        className="flex shrink-0 items-baseline gap-2 text-[13px] text-zinc-500"
        title={
          clocked
            ? `Started ${dayText(startNs)} ${clockText(startNs)}`
            : undefined
        }
      >
        <span className="whitespace-nowrap">
          <span
            ref={timeRef}
            data-testid="playback-time"
            style={{ minWidth: `${lengthText.length}ch` }}
            className={`inline-block text-right text-zinc-900 ${NUMBER}`}
          />{" "}
          <span className={NUMBER}>/ {lengthText}</span>
          {shape === "s" && " s"}
        </span>
        {clocked && (
          <span
            data-testid="playback-clock"
            className={`hidden whitespace-nowrap text-zinc-400 @3xl:inline ${NUMBER}`}
          >
            <span ref={dayRef} className="hidden @5xl:inline" />{" "}
            <span ref={clockRef} />
          </span>
        )}
      </p>
      <div
        ref={trackRef}
        role="slider"
        tabIndex={0}
        aria-label="Seek"
        aria-valuemin={0}
        aria-valuemax={Number(length / MS)}
        aria-valuenow={Number((playback.atNs - startNs) / MS)}
        data-testid="playback-track"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          seekAt(event.clientX);
        }}
        onPointerMove={(event) => {
          showHover(event.clientX);
          if (event.buttons === 1) seekAt(event.clientX);
        }}
        onPointerLeave={hideHover}
        aria-valuetext={elapsedText(playback.atNs - startNs, shape)}
        className={`group relative h-6 min-w-24 flex-1 cursor-pointer touch-none rounded-full ${FOCUS}`}
      >
        <div className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-100" />
        {length > 0n &&
          events.map((event) => {
            const from = Number(event.startNs - startNs) / Number(length);
            const to = Number(event.endNs - startNs) / Number(length);
            return (
              <div
                key={event.id}
                aria-hidden
                data-testid="playback-event"
                className="pointer-events-none absolute top-0 h-1 min-w-0.5 rounded-full"
                style={{
                  left: `${Math.min(100, Math.max(0, from * 100))}%`,
                  width: `${Math.max(0, (Math.min(1, to) - Math.max(0, from)) * 100)}%`,
                  background: eventColor?.(event) ?? "#a1a1aa",
                }}
              />
            );
          })}
        <div
          ref={windowRef}
          hidden
          aria-hidden
          data-testid="playback-shown"
          className="absolute top-1/2 h-3 -translate-y-1/2 rounded-full bg-zinc-200/70"
        />
        <div
          ref={rangeBandRef}
          hidden
          aria-hidden
          data-testid="playback-range-band"
          className="absolute top-1/2 h-2 -translate-y-1/2 rounded-full bg-indigo-500/25"
        />
        <div
          ref={fillRef}
          className="absolute top-1/2 left-0 h-1 -translate-y-1/2 rounded-full bg-indigo-500"
        />
        <div
          ref={headRef}
          className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-indigo-500 shadow-[0_0_0_2px_white]"
        />
        <div
          ref={hoverRef}
          hidden
          aria-hidden
          className="pointer-events-none absolute inset-y-0"
        >
          <div className="absolute top-1/2 h-3 w-px -translate-x-1/2 -translate-y-1/2 bg-zinc-400" />
          <span
            ref={hoverTextRef}
            className={`absolute bottom-full mb-1.5 -translate-x-1/2 rounded-md bg-white px-1.5 py-0.5 text-xs whitespace-nowrap text-zinc-900 ${NUMBER} ${FLOATING}`}
          />
        </div>
      </div>
      {hasRange && (
        <div
          ref={rangeElementRef}
          data-testid="playback-range"
          className="flex shrink-0 items-center gap-0.5 text-[13px] text-zinc-500"
        >
          <span className="mr-1.5 hidden @5xl:inline">Range</span>
          <span className={`whitespace-nowrap text-zinc-900 ${NUMBER}`}>
            {/* Each as wide as the longest it can be, so dragging moves nothing beside it. */}
            <span
              ref={rangeFromRef}
              data-testid="playback-range-from"
              style={{ minWidth: `${lengthText.length}ch` }}
              className="inline-block text-right"
            />
            {"–"}
            <span
              ref={rangeToRef}
              data-testid="playback-range-to"
              style={{ minWidth: `${lengthText.length}ch` }}
              className="inline-block"
            />
          </span>
          <span
            className={`ml-1.5 mr-1 hidden whitespace-nowrap @3xl:inline ${NUMBER}`}
          >
            <span
              ref={rangeLengthRef}
              data-testid="playback-range-length"
              style={{ minWidth: `${lengthText.length}ch` }}
              className="inline-block text-right"
            />
            {shape === "s" && " s"}
          </span>
          <DropdownMenu>
            <DropdownMenuTrigger
              data-testid="playback-range-menu"
              aria-label="What to do with the range"
              className={ICON_BUTTON}
            >
              <MoreIcon className="size-4" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" side="top">
              <DropdownMenuItem
                data-testid="playback-range-zoom"
                onClick={onZoomToRange}
              >
                Zoom the tracks to it
                <DropdownMenuShortcut>Z</DropdownMenuShortcut>
              </DropdownMenuItem>
              <DropdownMenuItem
                data-testid="playback-range-copy"
                onClick={() => {
                  const range = rangeRef?.current;
                  if (range)
                    void navigator.clipboard
                      ?.writeText(rangeCopy(range))
                      .catch(() => {});
                }}
              >
                Copy its start and end
                <DropdownMenuShortcut>
                  {mac ? "⌘C" : "Ctrl+C"}
                </DropdownMenuShortcut>
              </DropdownMenuItem>
              <DropdownMenuItem
                data-testid="playback-range-event"
                onClick={onMarkEvent}
              >
                Mark it as an event
                <DropdownMenuShortcut>
                  {mac ? "⌘E" : "Ctrl+E"}
                </DropdownMenuShortcut>
              </DropdownMenuItem>
              {onExport && (
                <DropdownMenuItem
                  data-testid="playback-range-export"
                  onClick={onExport}
                >
                  Export it to a new file
                  <DropdownMenuShortcut>
                    {mac ? "⇧⌘E" : "Ctrl+Shift+E"}
                  </DropdownMenuShortcut>
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
          <button
            type="button"
            data-testid="playback-range-clear"
            aria-label="Let the range go"
            aria-keyshortcuts="Escape"
            title="Let the range go (Esc on the tracks)"
            onClick={() => onRange?.(null, true)}
            className={ICON_BUTTON}
          >
            <XIcon className="size-3.5" />
          </button>
        </div>
      )}
      <Select
        value={playback.speed}
        onValueChange={(speed) => {
          if (speed !== null) change({ speed });
        }}
      >
        <SelectTrigger
          aria-label="Speed"
          data-testid="playback-speed"
          title="Speed (Shift+↑, Shift+↓)"
          variant="pill"
          className={NUMBER}
        >
          <SelectValue>{(speed: number) => speedText(speed)}</SelectValue>
        </SelectTrigger>
        <SelectContent className={NUMBER}>
          {SPEEDS.map((speed) => (
            <SelectItem key={speed} value={speed}>
              {speedText(speed)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <button
        type="button"
        aria-label="Loop"
        aria-pressed={playback.looping}
        data-testid="playback-loop"
        title={
          playback.looping
            ? `Looping${hasRange ? " the range" : ""}: press to stop`
            : hasRange
              ? "Loop the range"
              : "Loop"
        }
        onClick={() => change({ looping: !playback.looping })}
        className={clsx(
          PILL_BUTTON,
          "gap-1.5 pr-2.5 pl-2",
          playback.looping
            ? "bg-indigo-50 text-indigo-700 hover:bg-indigo-100"
            : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800",
        )}
      >
        <RectangleRepeatIcon className="size-3.5" />
        <span className="hidden @2xl:inline">Loop</span>
      </button>
    </div>
  );
}
