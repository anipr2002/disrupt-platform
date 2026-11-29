"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeStatus } from "@/lib/live/bridge";
import { canAct } from "@/lib/live/panel-act";
import { SourceSession } from "@/lib/live/panel-data";
import {
  BRIDGE_STATE_WORDS,
  sourceKey,
  sourceTitle,
} from "@/lib/live/recent-bridges";
import { isToggleListKey } from "@/lib/workbench/signal-list-toggle";
import {
  SourceDashboard,
  type SourceDashboardHandle,
} from "../dashboard/source-dashboard";
import { AlertTriangleIcon, SquareListIcon } from "../icons/bulk.generated";
import { DEFAULT_SPAN_NS } from "../trace-panel/trace-panel";
import type { View } from "../trace-panel/view";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { ICON_BUTTON, NUMBER, PILL_BUTTON } from "../ui/styles";
import { PlaybackBar } from "./playback-bar";
import { PROBLEMS_ID, ProblemsPanel } from "./problems-panel";
import { SourceStop } from "./source-stop";
import { TOPICS_ID, TopicsPanel } from "./topics-panel";

/** Where the choice to show the topic list is kept between runs. */
const TOPICS_KEY = "disrupt.live.topics.v1";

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
  onPlayback,
}: {
  link: DataLink;
  status: BridgeStatus;
  mac: boolean;
  onError: (message: string) => void;
  onDisconnect: () => void;
  /** Playback was changed here: ask how the source stands again at once. */
  onPlayback: () => void;
}) {
  const key = sourceKey(status) ?? "";
  const session = useMemo(() => new SourceSession(link), [link]);
  useEffect(() => session.noteStatus(status), [session, status]);

  // ── The sides ───────────────────────────────────────────────────────────────────
  const [topicsOpen, setTopicsOpen] = useState(true);
  const [problemsOpen, setProblemsOpen] = useState(false);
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

  const dashboard = useRef<SourceDashboardHandle>(null);
  const [controls, setControls] = useState<HTMLElement | null>(null);
  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  const viewRef = useRef<View>({ spanNs: DEFAULT_SPAN_NS, endNs: null });
  const pointerRef = useRef<bigint | null>(null);

  const files = status.kind === "files";
  const live = status.state === "connected";

  return (
    <section
      aria-label="Live"
      data-testid="live"
      data-state={status.state}
      data-kind={status.kind ?? "none"}
      className="flex min-h-0 flex-1 flex-col"
    >
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-zinc-100 px-4">
        <button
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
          className="flex min-w-0 items-center gap-2 text-[13px]"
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
            {sourceTitle(status.kind, key)}
          </span>
          {status.state !== "connected" && status.state !== "idle" && (
            <span className="truncate text-zinc-500">
              {BRIDGE_STATE_WORDS[status.state]}
              {status.problem ? ` ${status.problem}` : ""}
            </span>
          )}
          {files && status.problem && (
            <span className="truncate text-zinc-500">{status.problem}</span>
          )}
        </p>
        <div ref={setControls} className="flex min-w-0 items-center gap-2" />
        <div className="ml-auto flex min-w-0 items-center gap-2">
          {canAct(status.kind) && status.state !== "idle" && (
            <SourceStop link={link} mac={mac} />
          )}
          <button
            type="button"
            data-testid="source-close"
            onClick={onDisconnect}
            className={`${PILL_BUTTON} px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900`}
          >
            {files ? "Close" : "Disconnect"}
          </button>
          <button
            type="button"
            data-testid="problems-toggle"
            aria-expanded={problemsOpen}
            aria-controls={PROBLEMS_ID}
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
            Problems
            <span className={`text-xs ${NUMBER}`} data-testid="problem-count">
              {status.problems}
            </span>
          </button>
        </div>
      </div>

      <div className="flex min-h-0 flex-1">
        <SidePanel
          name="topics"
          open={topicsOpen}
          motion={motion}
          side="left"
          width="w-80"
        >
          <TopicsPanel
            link={link}
            open={topicsOpen}
            shown={marked}
            onShow={(topic) => dashboard.current?.showTopic(topic)}
          />
        </SidePanel>
        <div className="flex min-w-0 flex-1 flex-col">
          <SourceDashboard
            ref={dashboard}
            link={link}
            session={session}
            kind={status.kind}
            name={key}
            mac={mac}
            controls={controls}
            onShownTopics={setMarked}
            onError={onError}
            viewRef={viewRef}
            pointerRef={pointerRef}
            strip={!files}
          />
          {files && status.playback && (
            <PlaybackBar
              link={link}
              session={session}
              playback={status.playback}
              viewRef={viewRef}
              pointerRef={pointerRef}
              onChanged={onPlayback}
              onError={onError}
            />
          )}
        </div>
        <SidePanel
          name="problems"
          open={problemsOpen}
          motion={motion}
          side="right"
          width="w-96"
        >
          <ProblemsPanel link={link} open={problemsOpen} />
        </SidePanel>
      </div>
    </section>
  );
}
