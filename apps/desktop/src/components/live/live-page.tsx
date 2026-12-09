"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { askForVariable } from "@/lib/dashboard/ask-variable";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeStatus, SourceKind } from "@/lib/live/bridge";
import { comparedKey } from "@/lib/live/compare";
import { connectionOf } from "@/lib/live/connection";
import { canAct, stopSource } from "@/lib/live/panel-act";
import { SourceSession } from "@/lib/live/panel-data";
import { sourceKey, sourceTitle } from "@/lib/live/recent-bridges";
import { sliceOfRange } from "@/lib/timeline/ask-range";
import type { Plotted } from "@/lib/timeline/envelope";
import type { EventType } from "@/lib/timeline/event-types";
import {
  eventColors,
  inOrder,
  rangeOfEvent,
  stretchForNew,
  type TimelineEvent,
} from "@/lib/timeline/events";
import { exportableTopics } from "@/lib/timeline/export";
import { isEventKey, isExportKey, isTimelineKey } from "@/lib/timeline/keys";
import { type RangeNs, rangeCopy } from "@/lib/timeline/range";
import { type RangeActionId, rangeActions } from "@/lib/timeline/range-actions";
import { VideoJob } from "@/lib/video-export/job";
import { askAbout } from "@/lib/workbench/assistant-slice";
import type { LiveCommand, LiveShown } from "@/lib/workbench/command-palette";
import { isToggleListKey } from "@/lib/workbench/signal-list-toggle";
import {
  SourceDashboard,
  type SourceDashboardHandle,
} from "../dashboard/source-dashboard";
import { AlertTriangleIcon } from "../icons/bulk/alert-triangle";
import { MoreIcon } from "../icons/bulk/more";
import { SquareListIcon } from "../icons/bulk/square-list";
import type { EventChange } from "../timeline/event-card";
import { type Shown, TimelinePanel } from "../timeline/timeline-panel";
import { DEFAULT_SPAN_NS } from "../trace-panel/trace-panel";
import type { View } from "../trace-panel/view";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { ICON_BUTTON, NUMBER, PILL_BUTTON } from "../ui/styles";
import { ComparePopover } from "./compare-popover";
import { LostBand, Unreached } from "./connection-state";
import { ExportPopover } from "./export-popover";
import { ExportVideoPopover } from "./export-video-popover";
import { PlaybackBar } from "./playback-bar";
import { PROBLEMS_ID, ProblemsPanel } from "./problems-panel";
import { SourceStop } from "./source-stop";
import { TOPICS_ID, TopicsPanel } from "./topics-panel";

/** Where the choice to show the topic list is kept between runs. */
const TOPICS_KEY = "disrupt.live.topics.v1";

/** Where whether the timeline is shown, and its height, are kept between runs. */
const TIMELINE_KEY = "disrupt.live.timeline.v1";
const TIMELINE_HEIGHT = 240;
const TIMELINE_LOWEST = 96;

/** The timeline's height held between its least and most of the window. */
const timelineHeight = (height: number) =>
  Math.round(
    Math.min(
      Math.max(TIMELINE_LOWEST, height),
      Math.max(TIMELINE_LOWEST, window.innerHeight * 0.7),
    ),
  );

/**
 * The source open, as Foxglove lays out a source: a dashboard of panels over the page,
 * the topics summoned from the left and the problems from the right, and along the
 * bottom the strip of time the plots follow, or for files the playback bar.
 *
 * Every panel reaches its data through its own `PanelData` (`lib/live/panel-data.ts`),
 * so a topic is taken from a live source only while a panel shows it. The topic list
 * subscribes to nothing: a topic nothing shows has no rate.
 */
export function LivePage({
  link,
  status,
  mac,
  onError,
  onDisconnect,
  onConnect,
  onPlayback,
  onShown,
  commandsRef,
  paletteSlot,
  assistantSlot,
}: {
  link: DataLink;
  status: BridgeStatus;
  mac: boolean;
  onError: (message: string) => void;
  onDisconnect: () => void;
  /** Reaches for a live source at the address typed, in place of this one. */
  onConnect: (address: string, kind: Exclude<SourceKind, "files">) => void;
  /** Playback was changed here: ask how the source stands again at once. */
  onPlayback: () => void;
  /** Told what the command palette may offer here, as it changes. */
  onShown?: (shown: LiveShown | null) => void;
  /** Set to what the command palette does here. */
  commandsRef?: React.RefObject<((does: LiveCommand) => void) | null>;
  /** Given the place in the middle of this page's bar for the search pill. */
  paletteSlot?: (slot: HTMLElement | null) => void;
  /** Given the place in this page's bar for the button that shows the assistant. */
  assistantSlot?: (slot: HTMLElement | null) => void;
}) {
  const key = sourceKey(status) ?? "";
  const session = useMemo(() => new SourceSession(link), [link]);
  useEffect(() => session.noteStatus(status), [session, status]);

  // ── The sides ───────────────────────────────────────────────────────────────────
  const [topicsOpen, setTopicsOpen] = useState(true);
  const [problemsOpen, setProblemsOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  const [motion, setMotion] = useState<PanelMotion>("instant");
  useEffect(() => {
    setTopicsOpen(localStorage.getItem(TOPICS_KEY) !== "hidden");
  }, []);
  const toggleTopics = useCallback((how: PanelMotion) => {
    setMotion(how);
    setTopicsOpen((open) => {
      localStorage.setItem(TOPICS_KEY, open ? "hidden" : "shown");
      return !open;
    });
  }, []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isToggleListKey(event, mac)) return;
      event.preventDefault();
      toggleTopics("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, toggleTopics]);

  // ── The timeline, summoned under the dashboard ──────────────────────────────────
  const [timeline, setTimeline] = useState({
    open: false,
    height: TIMELINE_HEIGHT,
  });
  useEffect(() => {
    try {
      const kept = JSON.parse(localStorage.getItem(TIMELINE_KEY) ?? "null");
      if (kept && typeof kept.height === "number")
        setTimeline({ open: kept.open === true, height: kept.height });
    } catch {
      // Nothing kept, or not readable: the timeline starts hidden.
    }
  }, []);
  const keepTimeline = useCallback(
    (
      change: (was: { open: boolean; height: number }) => {
        open: boolean;
        height: number;
      },
    ) =>
      setTimeline((was) => {
        const next = change(was);
        try {
          localStorage.setItem(TIMELINE_KEY, JSON.stringify(next));
        } catch {
          // Kept for this run only.
        }
        return next;
      }),
    [],
  );
  const toggleTimeline = useCallback(
    () => keepTimeline((was) => ({ ...was, open: !was.open })),
    [keepTimeline],
  );
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isTimelineKey(event, mac)) return;
      event.preventDefault();
      toggleTimeline();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, toggleTimeline]);
  const shownRef = useRef<Shown | null>(null);
  // A seek from the tracks: one asked at a time, the latest kept while one is out, so
  // dragging across them never queues a backlog of seeks.
  const seeking = useRef<{ busy: boolean; next: bigint | null }>({
    busy: false,
    next: null,
  });
  const seek = useCallback(
    (ns: bigint) => {
      const state = seeking.current;
      if (state.busy) {
        state.next = ns;
        return;
      }
      state.busy = true;
      link
        .playback({ seekNs: ns })
        .then(({ playback, epoch }) => {
          session.notePlayback(playback);
          session.noteEpoch(epoch);
          onPlayback();
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        )
        .finally(() => {
          state.busy = false;
          const next = state.next;
          state.next = null;
          if (next !== null) seek(next);
        });
    },
    [link, session, onPlayback, onError],
  );

  // ── The range: chosen on the timeline or with I and O, drawn by both ────────────
  const rangeRef = useRef<RangeNs | null>(null);
  const [hasRange, setHasRange] = useState(false);
  const zoomToRangeRef = useRef(false);
  const recordingKind = status.kind === "files";
  const putRange = useCallback(
    (next: RangeNs | null, settled: boolean) => {
      rangeRef.current = next;
      setHasRange(next !== null);
      // A live source's range is the page's alone: nothing plays.
      if (!settled || !recordingKind) return;
      // Playback is held to it, in the engine, so it plays and loops just that.
      link
        .playback({ rangeNs: next ? [next.fromNs, next.toNs] : null })
        .then(({ playback, epoch }) => {
          session.notePlayback(playback);
          session.noteEpoch(epoch);
          onPlayback();
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        );
    },
    [link, session, onPlayback, onError, recordingKind],
  );
  // A live source starts with no range.
  useEffect(() => {
    void key;
    if (recordingKind) return;
    rangeRef.current = null;
    setHasRange(false);
  }, [key, recordingKind]);
  // Each source starts with the range its engine holds: none when just opened, the
  // one chosen before when the page was loaded again.
  const rangeOf = useRef<string | null>(null);
  const engineRange = status.playback?.rangeNs;
  useEffect(() => {
    if (engineRange === undefined || rangeOf.current === key) return;
    rangeOf.current = key;
    rangeRef.current = engineRange
      ? { fromNs: engineRange[0], toNs: engineRange[1] }
      : null;
    setHasRange(engineRange !== null);
  }, [key, engineRange]);

  // ── Comparing: another recording opened beside this one, in slot B ─────────────
  const comparedSig = comparedKey(status.compared ?? []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when what is compared changed
  const compared = useMemo(() => status.compared ?? [], [comparedSig]);
  /** Changes whenever the recordings are opened again: compared, slid or let go. */
  const openedAs = `${key}\n${comparedSig}`;
  const [interleaved, setInterleaved] = useState(true);
  /**
   * Opens the recording again with `others` compared, back where the playhead was and
   * with the range it had, as Foxglove keeps its place while a comparison changes.
   */
  const reopen = useCallback(
    async (others: { paths: string[]; offsetNs: bigint }[]) => {
      const at = session.playbackNow()?.atNs;
      const range = rangeRef.current;
      await link.sourceOpen("files", { paths: status.paths, compare: others });
      const { playback, epoch } = await link.playback({
        ...(at === undefined ? {} : { seekNs: at }),
        rangeNs: range ? [range.fromNs, range.toNs] : null,
      });
      session.notePlayback(playback);
      session.noteEpoch(epoch);
      onPlayback();
    },
    [link, session, status.paths, onPlayback],
  );
  const slide = useCallback(
    (offsetNs: bigint) => {
      const other = compared[0];
      if (!other) return;
      reopen([{ paths: other.paths, offsetNs }]).catch((error: unknown) =>
        onError(error instanceof Error ? error.message : String(error)),
      );
    },
    [compared, reopen, onError],
  );

  // ── Events: the recording's, shown on the timeline and the bar ─────────────────
  const [events, setEvents] = useState<readonly TimelineEvent[]>([]);
  const [editing, setEditing] = useState<string | null>(null);
  const fail = useCallback(
    (error: unknown) =>
      onError(error instanceof Error ? error.message : String(error)),
    [onError],
  );
  const recording = status.kind === "files" && status.state === "connected";
  useEffect(() => {
    void openedAs;
    setEvents([]);
    setEditing(null);
    if (!recording) return;
    let current = true;
    link
      .sourceEvents()
      .then((found) => {
        if (current) setEvents(found.events);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [link, openedAs, recording]);
  /** Marks an event over the range, or at the playhead, and opens its card. */
  const markEvent = useCallback(() => {
    const at = session.playbackNow()?.atNs;
    if (at === undefined) return;
    const { startNs, endNs } = stretchForNew(rangeRef.current, at);
    link
      .saveEvent({ startNs, endNs, metadata: {} })
      .then((made) => {
        setEvents((was) => inOrder([...was, made]));
        setEditing(made.id);
        keepTimeline((was) => ({ ...was, open: true }));
      })
      .catch(fail);
  }, [link, session, fail, keepTimeline]);
  const markEventRef = useRef(markEvent);
  markEventRef.current = markEvent;
  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isEventKey(event, mac)) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable]")) return;
      event.preventDefault();
      markEventRef.current();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, recording]);
  // ── Exporting the range to a new MCAP file ──────────────────────────────────────
  const [exportOpen, setExportOpen] = useState(false);
  const rangeElementRef = useRef<HTMLDivElement>(null);
  const openExport = useCallback(() => {
    if (rangeRef.current) setExportOpen(true);
  }, []);
  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isExportKey(event, mac)) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable]")) return;
      event.preventDefault();
      openExport();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, recording, openExport]);
  // ── Exporting the range as a video ──────────────────────────────────────────────
  const [videoOpen, setVideoOpen] = useState(false);
  // Kept by the page, so a video goes on while its popover is shut; the page gone, it
  // is cancelled and leaves nothing behind.
  const [videoJob] = useState(() => new VideoJob());
  useEffect(() => () => videoJob.cancel(), [videoJob]);
  const openVideo = useCallback(() => {
    if (rangeRef.current) setVideoOpen(true);
  }, []);
  // A range let go takes its export popovers with it.
  useEffect(() => {
    if (!hasRange) {
      setExportOpen(false);
      setVideoOpen(false);
    }
  }, [hasRange]);

  /** Jumps to an event: the playhead to its start and the range to its stretch. */
  const selectEvent = useCallback(
    (event: TimelineEvent) => {
      putRange(rangeOfEvent(event), true);
      seek(event.startNs);
      setEditing(event.id);
    },
    [putRange, seek],
  );
  const saveEvent = useCallback(
    (id: string, change: EventChange) => {
      link
        .saveEvent({ id, ...change })
        .then((saved) =>
          setEvents((was) =>
            inOrder(was.map((e) => (e.id === id ? saved : e))),
          ),
        )
        .catch((error: unknown) => {
          // The list given again lets go of an event dragged and not kept.
          setEvents((was) => [...was]);
          fail(error);
        });
    },
    [link, fail],
  );
  // ── Event types: names, colours and the properties events of each must give ─────
  const [eventTypes, setEventTypes] = useState<readonly EventType[]>([]);
  useEffect(() => {
    if (!recording) return;
    let current = true;
    link
      .eventTypes()
      .then((types) => {
        if (current) setEventTypes(types);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [link, recording]);
  const saveEventType = useCallback(
    async (was: string | null, type: EventType) => {
      setEventTypes(await link.saveEventType(was, type));
      // A type renamed is renamed in its events too.
      if (was !== null && was !== type.name)
        setEvents((await link.sourceEvents()).events);
    },
    [link],
  );
  const deleteEventType = useCallback(
    async (name: string) => setEventTypes(await link.deleteEventType(name)),
    [link],
  );
  const deleteEvent = useCallback(
    (id: string) => {
      setEditing(null);
      link
        .deleteEvent(id)
        .then(() => setEvents((was) => was.filter((e) => e.id !== id)))
        .catch(fail);
    },
    [link, fail],
  );
  const eventColor = useMemo(
    () => eventColors(events, eventTypes),
    [events, eventTypes],
  );

  // ── What the range's menu does ──────────────────────────────────────────────────
  const title = sourceTitle(status.kind, key);
  const sourceName = recordingKind
    ? `${title}, a recording`
    : `${title}, a live ROS source`;
  const actions = useMemo(
    () => rangeActions({ recording: recordingKind, assistant: true }, mac),
    [recordingKind, mac],
  );
  const recordedEnds = status.playback
    ? { startNs: status.playback.startNs, endNs: status.playback.endNs }
    : null;
  const recordedStart = recordedEnds?.startNs;
  const recordedEnd = recordedEnds?.endNs;
  /** Hands the range to the assistant, with what each topic did over it. */
  const askAboutRange = useCallback(() => {
    const range = rangeRef.current;
    if (!range) return;
    const data = session.panel("range-ask");
    sliceOfRange(
      (processor, body) => data.ask(processor, body),
      range,
      sourceName,
      recordingKind && recordedStart !== undefined && recordedEnd !== undefined
        ? { startNs: recordedStart, endNs: recordedEnd }
        : null,
    )
      .then((slice) => {
        askAbout(slice);
      })
      .catch(fail)
      .finally(() => data.dispose());
  }, [session, sourceName, recordingKind, recordedStart, recordedEnd, fail]);
  const onRangeAction = useCallback(
    (id: RangeActionId) => {
      switch (id) {
        case "zoom":
          zoomToRangeRef.current = true;
          keepTimeline((was) => ({ ...was, open: true }));
          break;
        case "copy": {
          const range = rangeRef.current;
          if (range)
            void navigator.clipboard
              ?.writeText(rangeCopy(range))
              .catch(() => {});
          break;
        }
        case "event":
          markEvent();
          break;
        case "export":
          openExport();
          break;
        case "video":
          openVideo();
          break;
        case "ask":
          askAboutRange();
          break;
      }
    },
    [keepTimeline, markEvent, openExport, openVideo, askAboutRange],
  );

  const dashboard = useRef<SourceDashboardHandle>(null);
  const [controls, setControls] = useState<HTMLElement | null>(null);
  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  const [plotted, setPlotted] = useState<readonly Plotted[]>([]);
  const keepPlotted = useCallback(
    (next: readonly Plotted[]) =>
      setPlotted((was) =>
        JSON.stringify(was) === JSON.stringify(next) ? was : next,
      ),
    [],
  );
  const viewRef = useRef<View>({ spanNs: DEFAULT_SPAN_NS, endNs: null });
  const pointerRef = useRef<bigint | null>(null);

  const files = status.kind === "files";
  const live = status.state === "connected";
  const connection = connectionOf(status);
  // Before a live source has ever answered there is nothing to show, arrange or stop.
  const unreached =
    connection.at === "reaching" || connection.at === "unreached";
  const stoppable =
    canAct(status.kind) && status.state !== "idle" && !unreached;

  // ── The command palette ─────────────────────────────────────────────────────────
  // The topics, for the palette to find by name whether or not the list is shown.
  const [topics, setTopics] = useState<LiveShown["topics"]>([]);
  /** Every topic of the recording, readable or not, for an export to hold. */
  const [ownTopics, setOwnTopics] = useState<readonly string[]>([]);
  useEffect(() => {
    if (!live) return;
    let current = true;
    const ask = () =>
      link
        .sourceTopics()
        .then((next) => {
          if (!current) return;
          const own = exportableTopics(next);
          setOwnTopics((before) =>
            before.join("\n") === own.join("\n") ? before : own,
          );
          setTopics((before) => {
            const readable = next
              .filter((t) => t.problem === null)
              .map(({ topic, schema }) => ({ topic, schema }));
            const same =
              before.length === readable.length &&
              before.every((t, i) => t.topic === readable[i]?.topic);
            return same ? before : readable;
          });
        })
        .catch(() => {});
    ask();
    const timer = setInterval(ask, 3000);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, live]);
  const playing = status.playback ? status.playback.playing : null;
  useEffect(() => {
    onShown?.({
      title,
      files,
      connected: live,
      canStop: stoppable,
      topics,
      topicsShown: topicsOpen,
      problemsShown: problemsOpen,
      playing,
      hasRange,
    });
  }, [
    hasRange,
    onShown,
    title,
    files,
    live,
    stoppable,
    topics,
    topicsOpen,
    problemsOpen,
    playing,
  ]);
  useEffect(() => () => onShown?.(null), [onShown]);
  if (commandsRef)
    commandsRef.current = (does: LiveCommand) => {
      switch (does.kind) {
        case "show-topic":
          dashboard.current?.showTopic(does.topic);
          break;
        case "add-panel":
          // The dashboard's own button, so its menu opens where it always does.
          controls
            ?.querySelector<HTMLButtonElement>('[data-testid="add-panel"]')
            ?.click();
          break;
        case "toggle-topics":
          toggleTopics("instant");
          break;
        case "toggle-problems":
          setMotion("instant");
          setProblemsOpen((open) => !open);
          break;
        case "play-pause":
          if (playing === null) break;
          link
            .playback({ playing: !playing })
            .then(({ playback, epoch }) => {
              session.notePlayback(playback);
              session.noteEpoch(epoch);
              onPlayback();
            })
            .catch((error: unknown) =>
              onError(error instanceof Error ? error.message : String(error)),
            );
          break;
        case "export-range":
          openExport();
          break;
        case "export-video":
          openVideo();
          break;
        case "ask-range":
          askAboutRange();
          break;
        case "stop":
          stopSource(link).catch(() => {});
          break;
        case "close":
          onDisconnect();
          break;
      }
    };

  return (
    <section
      aria-label="Live"
      data-testid="live"
      data-state={status.state}
      data-kind={status.kind ?? "none"}
      className="flex min-h-0 flex-1 flex-col"
    >
      {/* Three parts, the search in the middle of the bar whatever is either side of
        it (the owner's ask, 2026-12-09): the source and its dashboard on the left; on
        the right the assistant, the timeline and a menu of what is used rarely, with
        Compare and Problems coming out of it only while they have something to say.
        A container, so what is in it gives way as it narrows (a side panel open
        beside it): the title is cut first, then words go from the search pill and Add
        panel, leaving their icons; nothing is drawn over anything. */}
      <div
        data-testid="source-bar"
        className="brand-bar @container/bar grid h-11 shrink-0 grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-3 border-b border-zinc-100 px-4"
      >
        <div className="flex min-w-0 items-center gap-2">
          <button
            tabIndex={0}
            type="button"
            aria-label={topicsOpen ? "Hide topics" : "Show topics"}
            aria-expanded={topicsOpen}
            aria-controls={TOPICS_ID}
            aria-keyshortcuts={mac ? "Meta+B" : "Control+B"}
            title={`${topicsOpen ? "Hide" : "Show"} topics (${mac ? "⌘B" : "Ctrl+B"})`}
            onClick={(event) =>
              toggleTopics(event.detail === 0 ? "instant" : "slide")
            }
            className={`-ml-1.5 ${ICON_BUTTON}`}
          >
            <SquareListIcon className="size-4" />
          </button>
          <p
            data-testid="bridge-state"
            className="flex min-w-16 shrink items-center gap-2 text-[13px]"
            title={
              status.problem ?? (files ? status.paths.join("\n") : undefined)
            }
          >
            <span
              aria-hidden
              className={clsx(
                "size-1.5 shrink-0 rounded-full",
                live && !files ? "bg-indigo-500" : "bg-zinc-300",
              )}
            />
            <span className="truncate font-medium tracking-tighter text-zinc-900">
              {title}
            </span>
            {/* How it stands is said where there is room, under this bar: in place of
              the dashboard before it ever answers, over it once lost. The bar keeps
              its words, so nothing in it moves when the connection does. */}
            {files && status.problem && (
              <span className="truncate text-zinc-500">{status.problem}</span>
            )}
          </p>
          <div ref={setControls} className="flex min-w-0 items-center gap-2" />
        </div>
        {/* The search pill, put here by the workbench, so this page has one bar. */}
        <div ref={paletteSlot} className="flex items-center justify-center" />
        <div className="flex min-w-0 items-center justify-end gap-2">
          <div ref={assistantSlot} className="flex items-center empty:hidden" />
          {stoppable && <SourceStop link={link} mac={mac} />}
          {files && live && (compareOpen || compared.length > 0) && (
            <ComparePopover
              open={compareOpen}
              onOpenChange={setCompareOpen}
              paths={status.paths}
              compared={compared}
              events={events}
              interleaved={interleaved}
              onCompare={(others) =>
                reopen([{ paths: others, offsetNs: 0n }]).then(() =>
                  keepTimeline((was) => ({ ...was, open: true })),
                )
              }
              onSlide={slide}
              onInterleaved={setInterleaved}
              onStop={() => {
                reopen([]).catch((error: unknown) =>
                  onError(
                    error instanceof Error ? error.message : String(error),
                  ),
                );
              }}
            />
          )}
          {!unreached && (
            <button
              tabIndex={0}
              type="button"
              data-testid="timeline-toggle"
              aria-expanded={timeline.open}
              aria-keyshortcuts={mac ? "Meta+J" : "Control+J"}
              title={`${timeline.open ? "Hide" : "Show"} the timeline (${mac ? "⌘J" : "Ctrl+J"})`}
              onClick={toggleTimeline}
              className={clsx(
                PILL_BUTTON,
                "px-2.5",
                timeline.open
                  ? "bg-zinc-100 text-zinc-900"
                  : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
              )}
            >
              Timeline
            </button>
          )}
          {(status.problems > 0 || problemsOpen) && (
            <button
              tabIndex={0}
              type="button"
              data-testid="problems-toggle"
              aria-expanded={problemsOpen}
              aria-controls={PROBLEMS_ID}
              title={`${problemsOpen ? "Hide" : "Show"} the problems`}
              onClick={(event) => {
                setMotion(event.detail === 0 ? "instant" : "slide");
                setProblemsOpen((open) => !open);
              }}
              className={clsx(
                PILL_BUTTON,
                "gap-1.5 px-2.5",
                problemsOpen
                  ? "bg-zinc-100 text-zinc-900"
                  : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
              )}
            >
              <AlertTriangleIcon className="size-3.5 text-zinc-400" />
              <span className="@max-[60rem]/bar:sr-only">Problems</span>
              {status.problems > 0 && (
                <span
                  className={`text-xs text-zinc-900 ${NUMBER}`}
                  data-testid="problem-count"
                >
                  {status.problems}
                </span>
              )}
            </button>
          )}
          <DropdownMenu>
            <DropdownMenuTrigger
              data-testid="source-more"
              aria-label="More"
              title="Variables, compare, problems, close"
              className={clsx(
                ICON_BUTTON,
                "-mr-1.5 data-popup-open:bg-zinc-100",
              )}
            >
              <MoreIcon className="size-4" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" side="bottom">
              <DropdownMenuItem
                data-testid="source-more-variables"
                onClick={() => askForVariable()}
              >
                Variables
              </DropdownMenuItem>
              {files && live && (
                <DropdownMenuItem
                  data-testid="source-more-compare"
                  onClick={() => setCompareOpen(true)}
                >
                  Compare with another recording
                </DropdownMenuItem>
              )}
              <DropdownMenuItem
                data-testid="source-more-problems"
                onClick={() => {
                  setMotion("instant");
                  setProblemsOpen((open) => !open);
                }}
              >
                {problemsOpen ? "Hide the problems" : "Problems"}
                {status.problems > 0 && (
                  <DropdownMenuShortcut>{status.problems}</DropdownMenuShortcut>
                )}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                data-testid="source-close"
                onClick={onDisconnect}
              >
                {files ? "Close the recording" : "Disconnect"}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      {/* Clipped sideways: a floating side panel put away waits just past the right
          edge, which would otherwise make the page wider than the window. */}
      <div className="flex min-h-0 flex-1 overflow-x-clip">
        <SidePanel
          name="topics"
          open={topicsOpen}
          motion={motion}
          side="left"
          width="w-80"
        >
          <TopicsPanel
            link={link}
            connection={connection}
            kind={status.kind}
            sinceNs={status.sinceNs}
            open={topicsOpen}
            shown={marked}
            onShow={(topic) => dashboard.current?.showTopic(topic)}
          />
        </SidePanel>
        {unreached ? (
          <Unreached
            connection={connection}
            kind={status.kind}
            onConnect={(address) =>
              onConnect(
                address,
                status.kind === "rosbridge" ? "rosbridge" : "foxglove",
              )
            }
            onCancel={onDisconnect}
          />
        ) : (
          <div
            className={clsx(
              "relative flex min-w-0 flex-1 flex-col",
              // What a lost source last sent stays readable, but nothing in it may
              // look live: dimmed at once, with no transition, and the time strip's
              // Live chip made grey (its own component cannot know the source is lost).
              connection.at === "lost" &&
                "[&>*:not([data-testid=source-lost])]:opacity-60 [&_[data-testid=scene-time-live]]:bg-transparent [&_[data-testid=scene-time-live]]:text-zinc-500 [&_[data-testid=scene-time-live]>span]:bg-zinc-300",
            )}
          >
            {connection.at === "lost" && (
              <LostBand connection={connection} onStopTrying={onDisconnect} />
            )}
            <SourceDashboard
              ref={dashboard}
              link={link}
              session={session}
              kind={status.kind}
              name={key}
              mac={mac}
              controls={controls}
              onShownTopics={setMarked}
              onPlotted={keepPlotted}
              onError={onError}
              viewRef={viewRef}
              pointerRef={pointerRef}
              strip={!files}
              compared={compared}
            />
            {timeline.open && (
              <TimelinePanel
                session={session}
                sourceKey={key}
                live={!files}
                viewRef={viewRef}
                shownRef={shownRef}
                onSeek={seek}
                height={timeline.height}
                onHeight={(height) =>
                  keepTimeline((was) => ({
                    ...was,
                    height: timelineHeight(height),
                  }))
                }
                onError={onError}
                panelSource={
                  files
                    ? "file"
                    : status.kind === "rosbridge"
                      ? "rosbridge"
                      : "bridge"
                }
                onOpen={(dropped) => dashboard.current?.openDropped(dropped)}
                link={link}
                plotted={plotted}
                mac={mac}
                rangeRef={rangeRef}
                onRange={putRange}
                hasRange={hasRange}
                rangeActions={actions}
                onRangeAction={onRangeAction}
                zoomToRangeRef={zoomToRangeRef}
                events={files ? events : undefined}
                compared={compared}
                openedAs={openedAs}
                interleaved={interleaved}
                onSlide={slide}
                editing={editing}
                onSelectEvent={selectEvent}
                onCloseEvent={() => setEditing(null)}
                onSaveEvent={saveEvent}
                onDeleteEvent={deleteEvent}
                eventTypes={eventTypes}
                onSaveType={saveEventType}
                onDeleteType={deleteEventType}
              />
            )}
            {files && status.playback && (
              <PlaybackBar
                shownRef={timeline.open ? shownRef : undefined}
                link={link}
                session={session}
                playback={status.playback}
                viewRef={viewRef}
                pointerRef={pointerRef}
                onChanged={onPlayback}
                onError={onError}
                rangeRef={rangeRef}
                hasRange={hasRange}
                onRange={putRange}
                rangeActions={actions}
                onRangeAction={onRangeAction}
                events={events}
                eventColor={eventColor}
                rangeElementRef={rangeElementRef}
              />
            )}
            {files && status.playback && (
              <ExportPopover
                link={link}
                open={exportOpen && hasRange}
                onOpenChange={setExportOpen}
                anchor={rangeElementRef}
                rangeRef={rangeRef}
                startNs={status.playback.startNs}
                endNs={status.playback.endNs}
                paths={status.paths}
                topics={ownTopics}
              />
            )}
            {files && status.playback && (
              <ExportVideoPopover
                link={link}
                session={session}
                job={videoJob}
                open={videoOpen && hasRange}
                onOpenChange={setVideoOpen}
                anchor={rangeElementRef}
                rangeRef={rangeRef}
                startNs={status.playback.startNs}
                endNs={status.playback.endNs}
                paths={status.paths}
              />
            )}
          </div>
        )}
        <SidePanel
          name="problems"
          open={problemsOpen}
          motion={motion}
          side="right"
          width="w-96"
          onDisplaced={() => setProblemsOpen(false)}
        >
          <ProblemsPanel link={link} open={problemsOpen} />
        </SidePanel>
      </div>
    </section>
  );
}
