"use client";

import { clsx } from "clsx";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  addPanel,
  changePanel,
  findPanel,
  LONGEST_NAME,
  type Node,
  type Panel,
  type Placed,
  removePanel,
} from "@/lib/dashboard/layout";
import { freshPanelId } from "@/lib/dashboard/panels";
import { DashboardStore } from "@/lib/dashboard/store";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeStatus, BridgeTopic, PlotStatus } from "@/lib/live/bridge";
import {
  problemsByPath,
  shownTopics,
  showTopic,
  signalsByPath,
} from "@/lib/live/panels";
import { BRIDGE_STATE_WORDS, bridgeTitle } from "@/lib/live/recent-bridges";
import { wantsKey, wantsOf } from "@/lib/live/wants";
import type { PlotCursor } from "@/lib/scene/moment";
import { isToggleListKey } from "@/lib/workbench/signal-list-toggle";
import { DashboardGrid } from "../dashboard/grid";
import { PlotPanel, Plots, PlotsLayer } from "../dashboard/plots";
import { DashboardSwitcher } from "../dashboard/switcher";
import {
  AlertTriangleIcon,
  PlusIcon,
  SquareListIcon,
} from "../icons/bulk.generated";
import { TimeStrip } from "../scene/time-strip";
import { DEFAULT_SPAN_NS } from "../trace-panel/trace-panel";
import type { View } from "../trace-panel/view";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import {
  FOCUS,
  HAIRLINE,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
} from "../ui/styles";
import { type LiveChosen, LivePicker, type LivePicking } from "./live-picker";
import { PROBLEMS_ID, ProblemsPanel } from "./problems-panel";
import { RawMessagesPanel } from "./raw-messages-panel";
import { TOPICS_ID, TopicsPanel } from "./topics-panel";

/** How often the engine is asked whether a dashboard changed. */
const ASK_EVERY_MS = 1000;
/** Where the choice to show the topic list is kept between runs. */
const TOPICS_KEY = "disrupt.live.topics.v1";

const randomId = () => crypto.randomUUID().replaceAll("-", "");

/**
 * A ROS bridge, live, as Foxglove lays out a live source: panels tiled over the page
 * (Raw Messages and Plots, in splits and tab stacks, several named dashboards kept per
 * bridge address by the engine), the topics summoned from the left and the problems
 * from the right, and the strip of time along the bottom that the plots follow.
 *
 * What the page shows is told to the engine as it changes, so a topic is taken from the
 * bridge only while a panel shows it or the topic list is open.
 */
export function LivePage({
  link,
  status,
  mac,
  onError,
  onDisconnect,
}: {
  link: DataLink;
  status: BridgeStatus;
  mac: boolean;
  onError: (message: string) => void;
  onDisconnect: () => void;
}) {
  const url = status.url ?? "";
  const store = useMemo(() => new DashboardStore(link, url), [link, url]);
  const state = useSyncExternalStore(
    store.subscribe,
    store.current,
    store.current,
  );
  useEffect(() => {
    store.start();
    void store.refresh();
    const asking = setInterval(() => void store.refresh(), ASK_EVERY_MS);
    return () => {
      clearInterval(asking);
      store.stop();
    };
  }, [store]);

  const shown = state.dashboards.find((d) => d.id === state.shown) ?? null;
  const layout = shown?.layout ?? null;
  const shownId = shown?.id ?? null;

  // A bridge opened here for the first time is given an empty dashboard to fill.
  const offering = useRef(false);
  useEffect(() => {
    if (!state.ready || state.dashboards.length > 0 || offering.current) return;
    offering.current = true;
    void store.create({
      id: `d-${randomId().slice(0, 12)}`,
      name: "Dashboard",
      layout: null,
    });
  }, [state.ready, state.dashboards.length, store]);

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

  // ── What this window shows, told to the engine ──────────────────────────────────
  const wants = wantsOf(layout, topicsOpen);
  const key = wantsKey(wants);
  const [said, setSaid] = useState<PlotStatus[]>([]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the wants changed
  useEffect(() => {
    let current = true;
    link
      .bridgeWants(wants)
      .then((plots) => {
        if (current) setSaid(plots);
      })
      .catch((error: unknown) =>
        onError(error instanceof Error ? error.message : String(error)),
      );
    return () => {
      current = false;
    };
  }, [link, key, onError]);
  // Leaving the page shows nothing of the bridge, so nothing is taken for it.
  useEffect(
    () => () => {
      link.bridgeWants({ topics: [], paths: [], all: false }).catch(() => {});
    },
    [link],
  );
  // The engine says again each second how each path stands, as topics come and go.
  const plotStatuses = status.plots.length > 0 ? status.plots : said;
  const idsKey = JSON.stringify(plotStatuses);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when they changed
  const idByName = useMemo(() => signalsByPath(plotStatuses), [idsKey]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: as above
  const whyByName = useMemo(() => problemsByPath(plotStatuses), [idsKey]);

  // ── Panels ──────────────────────────────────────────────────────────────────────
  const [focused, setFocused] = useState<string | null>(null);
  const [maximised, setMaximised] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new dashboard is what resets it
  useEffect(() => {
    setMaximised(null);
    setFocused(null);
  }, [shownId]);
  useEffect(() => {
    if (focused && !findPanel(layout, focused)) setFocused(null);
    if (maximised && !findPanel(layout, maximised)) setMaximised(null);
  }, [layout, focused, maximised]);

  const changeLayout = useCallback(
    (next: Node | null) => {
      if (!shownId) return;
      store.change(shownId, (d) =>
        d.layout === next ? d : { ...d, layout: next },
      );
    },
    [store, shownId],
  );
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  const focusedRef = useRef(focused);
  focusedRef.current = focused;

  const placedRef = useRef<Placed | null>(null);
  const pointerRef = useRef<bigint | null>(null);
  const viewRef = useRef<View>({ spanNs: DEFAULT_SPAN_NS, endNs: null });
  const cursorRef = useRef<PlotCursor | null>(null);
  const momentRef = useRef<HTMLSpanElement>(null);
  const plots = useMemo(() => new Plots(viewRef, pointerRef), []);

  const showRaw = useCallback(
    (topic: string) => {
      const now = layoutRef.current;
      const near =
        focusedRef.current && findPanel(now, focusedRef.current)
          ? focusedRef.current
          : null;
      const next = showTopic(now, topic, near, randomId);
      changeLayout(next.layout);
      setFocused(next.id);
    },
    [changeLayout],
  );

  // ── Choosing panels ─────────────────────────────────────────────────────────────
  const [picking, setPicking] = useState<LivePicking | null>(null);
  const [anchor, setAnchor] = useState<Element | null>(null);
  const [instant, setInstant] = useState(false);
  const [pickerTopics, setPickerTopics] = useState<BridgeTopic[]>([]);
  const addButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!picking) return;
    link
      .bridgeTopics()
      .then(setPickerTopics)
      .catch(() => {});
  }, [link, picking]);
  const openAdd = (fromKeys: boolean) => {
    setAnchor(addButton.current);
    setInstant(fromKeys);
    setPicking({ kind: "add" });
  };
  const openEdit = (panel: Panel) => {
    const tab = document.querySelector(
      `[role=tab][data-panel-id="${CSS.escape(panel.id)}"]`,
    );
    setAnchor(tab ?? addButton.current);
    setInstant(false);
    setPicking({ kind: "edit", panel });
  };
  const onChosen = (chosen: LiveChosen) => {
    const now = layoutRef.current;
    if (picking?.kind === "edit") {
      const id = picking.panel.id;
      changeLayout(changePanel(now, id, () => ({ ...chosen, id }) as Panel));
      return;
    }
    const panel = {
      ...chosen,
      id: freshPanelId(chosen.kind, now, randomId),
    } as Panel;
    const near = focused && findPanel(now, focused) ? focused : null;
    const rect = near ? placedRef.current?.panels.get(near) : undefined;
    const zone = rect && rect.height > rect.width ? "bottom" : "right";
    changeLayout(addPanel(now, panel, near, zone));
    setFocused(panel.id);
  };

  // ── Dashboards ──────────────────────────────────────────────────────────────────
  const freshName = (base: string) => {
    const taken = new Set(state.dashboards.map((d) => d.name));
    if (!taken.has(base)) return base;
    for (let n = 2; ; n++) {
      const name = `${base} ${n}`;
      if (!taken.has(name)) return name;
    }
  };

  const plottedIds = useMemo(() => [...idByName.values()], [idByName]);
  const marked = useMemo(() => shownTopics(layout), [layout]);

  const renderPanel = (panel: Panel) => {
    switch (panel.kind) {
      case "raw_messages":
        return <RawMessagesPanel link={link} topic={panel.topic} />;
      case "plot":
        return (
          <PlotPanel
            id={panel.id}
            signals={panel.signals}
            plots={plots}
            known={(name) => idByName.has(name)}
            why={(name) => whyByName.get(name) ?? null}
            onChoose={() => openEdit(panel)}
          />
        );
      default:
        return (
          <p className="px-3 py-2 text-[13px] text-zinc-500">
            A ROS bridge's dashboard shows raw messages and plots.
          </p>
        );
    }
  };

  const live = status.state === "connected";
  const counts = status.problems;

  return (
    <section
      aria-label="Live"
      data-testid="live"
      data-state={status.state}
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
          title={status.problem ?? undefined}
        >
          <span
            aria-hidden
            className={clsx(
              "size-1.5 shrink-0 rounded-full",
              live ? "bg-indigo-500" : "bg-zinc-300",
            )}
          />
          <span className="truncate font-medium tracking-tighter text-zinc-900">
            {bridgeTitle(url)}
          </span>
          {status.state !== "connected" && status.state !== "idle" && (
            <span className="truncate text-zinc-500">
              {BRIDGE_STATE_WORDS[status.state]}
              {status.problem ? ` ${status.problem}` : ""}
            </span>
          )}
        </p>
        {state.dashboards.length > 0 && (
          <DashboardSwitcher
            dashboards={state.dashboards}
            shown={shown}
            onShow={(id) => void store.show(id)}
            onNew={() =>
              void store.create({
                id: `d-${randomId().slice(0, 12)}`,
                name: freshName("Dashboard"),
                layout: null,
              })
            }
            onRename={(name) => {
              if (shownId) store.change(shownId, (d) => ({ ...d, name }));
            }}
            onDuplicate={() => {
              if (!shown) return;
              void store.create({
                ...structuredClone(shown),
                id: `d-${randomId().slice(0, 12)}`,
                name: freshName(`${shown.name} copy`.slice(0, LONGEST_NAME)),
              });
            }}
            onDelete={() => {
              if (shownId) void store.remove(shownId);
            }}
          />
        )}
        <button
          ref={addButton}
          type="button"
          data-testid="add-panel"
          disabled={!shown}
          onClick={(event) => openAdd(event.detail === 0)}
          className={clsx(
            PILL_BUTTON,
            HAIRLINE,
            "gap-1 pr-3 pl-2 text-zinc-700 hover:bg-zinc-50 disabled:opacity-40",
          )}
        >
          <PlusIcon className="size-3.5" />
          Add panel
        </button>
        {state.problem && (
          <span className="min-w-0 truncate text-[13px] text-zinc-500">
            {state.problem}
          </span>
        )}
        <div className="ml-auto flex items-center gap-2">
          <button
            type="button"
            onClick={onDisconnect}
            className={`${PILL_BUTTON} px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900`}
          >
            Disconnect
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
              {counts}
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
            onShow={showRaw}
          />
        </SidePanel>
        <div className="flex min-w-0 flex-1 flex-col">
          {state.ready && state.dashboards.length === 0 ? (
            <div className="grid flex-1 place-items-center">
              <p className="text-[13px] text-zinc-500">Making a dashboard…</p>
            </div>
          ) : (
            <DashboardGrid
              layout={layout}
              onLayout={changeLayout}
              focused={focused}
              onFocus={setFocused}
              maximised={maximised}
              onMaximise={setMaximised}
              placedRef={placedRef}
              renderPanel={renderPanel}
              clear={(panel) => panel.kind === "plot"}
              onEdit={openEdit}
              editable={(panel) =>
                panel.kind === "plot" || panel.kind === "raw_messages"
              }
              onClose={(id) => changeLayout(removePanel(layoutRef.current, id))}
              mac={mac}
              behind={
                <PlotsLayer
                  plots={plots}
                  link={link}
                  idByName={idByName}
                  onError={onError}
                />
              }
              empty={
                <div className="absolute inset-0 grid place-items-center">
                  <div className="flex max-w-xs flex-col items-center gap-3 text-center">
                    <p className="text-[13px] text-pretty text-zinc-500">
                      Press a topic to read its latest message, or add a plot of
                      any number in one.
                    </p>
                    <button
                      type="button"
                      onClick={(event) => openAdd(event.detail === 0)}
                      className={`${PILL_BUTTON} gap-1 bg-zinc-900 pr-3 pl-2 font-medium text-white hover:bg-zinc-700 ${FOCUS}`}
                    >
                      <PlusIcon className="size-3.5" />
                      Add panel
                    </button>
                  </div>
                </div>
              }
            />
          )}
          <div className="border-t border-zinc-100">
            <TimeStrip
              link={link}
              signalIds={plottedIds}
              viewRef={viewRef}
              cursorRef={cursorRef}
              momentRef={momentRef}
              playback={false}
            />
          </div>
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

      <LivePicker
        link={link}
        picking={picking}
        anchor={anchor}
        topics={pickerTopics}
        onClose={() => setPicking(null)}
        onChosen={onChosen}
        instant={instant}
      />
    </section>
  );
}
