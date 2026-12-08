"use client";

import { clsx } from "clsx";
import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { createPortal } from "react-dom";
import {
  changePanel,
  findPanel,
  LONGEST_NAME,
  type Node,
  type Panel,
  type Placed,
  panelsOf,
  removePanel,
} from "@/lib/dashboard/layout";
import { spotFor } from "@/lib/dashboard/placement";
import { DashboardStore } from "@/lib/dashboard/store";
import type { Variables } from "@/lib/dashboard/variables";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeTopic, PlotStatus, SourceKind } from "@/lib/live/bridge";
import type { ComparedRecording } from "@/lib/live/compare";
import {
  type SourcePanelData,
  type SourceSession,
  topicOfPath,
} from "@/lib/live/panel-data";
import {
  plottedPaths,
  problemsByPath,
  shownTopics,
  showTopic,
  signalsByPath,
} from "@/lib/live/panels";
import { LAYOUT_FILE, saveText } from "@/lib/save-text";
import type { PlotCursor } from "@/lib/scene/moment";
import { browserIo } from "@/lib/user-scripts/browser-io";
import { ScriptRuntime } from "@/lib/user-scripts/scripts-runtime";
import { ScriptsStore, type UserNodes } from "@/lib/user-scripts/scripts-store";
import type { SourceKind as PanelSourceKind } from "@/panels/context";
import type { Dropped } from "@/panels/describe";
import { PANELS } from "@/panels/list";
import { findDefinition, titleOf } from "@/panels/registry";
import { PlusIcon } from "../icons/bulk/plus";
import { XIcon } from "../icons/bulk/x";
import { type LiveChosen, LivePicker } from "../live/live-picker";
import { RawMessagesPanel } from "../live/raw-messages-panel";
import { TimeStrip } from "../scene/time-strip";
import type { View } from "../trace-panel/view";
import { HAIRLINE, ICON_BUTTON, PILL_BUTTON } from "../ui/styles";
import { PanelDashboard, type PanelDashboardHandle } from "./panel-dashboard";
import { BRIDGE_PANELS } from "./panel-menu";
import { PlotPanel, Plots, PlotsLayer } from "./plots";
import { DashboardSwitcher } from "./switcher";
import { VariablesPopover } from "./variables-popover";

const NO_VARIABLES: Variables = {};
const NO_SCRIPTS: UserNodes = {};
/** The panel the user scripts' runtime wants their inputs as. */
const SCRIPTS_PANEL = "user-scripts";

/** How often the engine is asked whether a dashboard changed. */
const ASK_EVERY_MS = 1000;
/** How often Plot's processor is asked how each path stands, as topics come and go. */
const PLOTS_EVERY_MS = 1000;

const randomId = () => crypto.randomUUID().replaceAll("-", "");

/** What each kind of source is to the panel registry (`src/panels/context.ts`). */
const PANEL_SOURCE: Record<SourceKind, PanelSourceKind> = {
  foxglove: "bridge",
  rosbridge: "rosbridge",
  files: "file",
};

/** What the page can ask of the dashboard. */
export interface SourceDashboardHandle {
  /**
   * Shows a topic's latest message: the Raw Messages panel showing it brought forward,
   * or a new one of the registry's beside the panel last selected.
   */
  showTopic(topic: string): void;
  /** A new panel suited to `dropped`, as a topic dropped on empty space makes. */
  openDropped(dropped: Dropped): void;
}

/**
 * The source's dashboards: any panels tiled over the page (`PanelDashboard`: the
 * registry's, Plots, Raw Messages, Tab panels, in splits and tab stacks, several named
 * dashboards kept per source by the engine). Each panel reaches its data only through
 * its own `PanelData` from `session`, and its topics and moment from the session too.
 * The dashboard switcher and "Add panel" are drawn into the page's bar, at `controls`;
 * "Add panel" opens the dashboard's own menu of the registry's panels.
 */
export const SourceDashboard = forwardRef<
  SourceDashboardHandle,
  {
    link: DataLink;
    session: SourceSession;
    /** The kind of source; none before one is open. */
    kind: SourceKind | null;
    /** What the dashboards are kept under: the source's address or files. */
    name: string;
    mac: boolean;
    /** Where the dashboard's own controls go in the page's bar. */
    controls: HTMLElement | null;
    /** Told which topics a panel shows, for the topic list to mark. */
    onShownTopics: (topics: ReadonlySet<string>) => void;
    /** Told every path a Plot draws, in its colour, for the timeline's envelopes. */
    onPlotted?: (plotted: readonly { path: string; color: string }[]) => void;
    onError: (message: string) => void;
    viewRef: React.RefObject<View>;
    pointerRef: React.RefObject<bigint | null>;
    /** The strip of time along the bottom, for a live source; files have a playback bar. */
    strip: boolean;
    /** The recordings compared with the files open, for panels that draw from each. */
    compared?: readonly ComparedRecording[];
  }
>(function SourceDashboard(
  {
    compared,
    link,
    session,
    kind,
    name,
    mac,
    controls,
    onShownTopics,
    onPlotted,
    onError,
    viewRef,
    pointerRef,
    strip,
  },
  ref,
) {
  const store = useMemo(() => new DashboardStore(link, name), [link, name]);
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

  // A source opened here for the first time is given an empty dashboard to fill.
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

  // ── Each panel's data ─────────────────────────────────────────────────────────────
  const datas = useRef(new Map<string, SourcePanelData>());
  const dataFor = useCallback(
    (id: string) => {
      let data = datas.current.get(id);
      if (!data) {
        data = session.panel(id);
        datas.current.set(id, data);
      }
      return data;
    },
    [session],
  );
  const panels = useMemo(() => panelsOf(layout), [layout]);
  // A panel that leaves the dashboard wants nothing any more.
  useEffect(() => {
    const here = new Set(panels.map((panel) => panel.id));
    for (const [id, data] of datas.current) {
      if (!here.has(id)) {
        data.dispose();
        datas.current.delete(id);
      }
    }
  }, [panels]);
  useEffect(() => {
    const held = datas.current;
    return () => {
      for (const data of held.values()) data.dispose();
      held.clear();
    };
  }, []);

  // ── Plots: each panel wants its paths' topics and asks Plot how they stand ──────
  const plotted = useMemo(
    () =>
      panels.flatMap((panel) =>
        panel.kind === "plot" ? [{ id: panel.id, paths: panel.signals }] : [],
      ),
    [panels],
  );
  const plottedKey = JSON.stringify(plotted);
  const [statuses, setStatuses] = useState<PlotStatus[]>([]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the plots changed
  useEffect(() => {
    let current = true;
    let said = "";
    const ask = () => {
      Promise.all(
        plotted.map(({ id, paths }) => {
          const data = dataFor(id);
          data.want(paths.map(topicOfPath));
          return data
            .ask<{ plots: PlotStatus[] }>("plot", { paths })
            .then((answer) =>
              answer instanceof ArrayBuffer ? [] : answer.plots,
            );
        }),
      )
        .then((all) => {
          const next = all.flat();
          const key = JSON.stringify(next);
          if (current && key !== said) {
            said = key;
            setStatuses(next);
          }
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        );
    };
    ask();
    const timer = setInterval(ask, PLOTS_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [plottedKey, dataFor, onError]);
  const idsKey = JSON.stringify(statuses);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when they changed
  const idByName = useMemo(() => signalsByPath(statuses), [idsKey]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: as above
  const whyByName = useMemo(() => problemsByPath(statuses), [idsKey]);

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

  const changeVariables = useCallback(
    (next: Variables) => {
      if (!shownId) return;
      store.change(shownId, (d) => {
        const { globalVariables: _, ...rest } = d;
        return Object.keys(next).length > 0
          ? { ...rest, globalVariables: { ...next } }
          : rest;
      });
    },
    [store, shownId],
  );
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

  // ── User scripts: run while the dashboard shown has some ─────────────────────────
  const scripts = useMemo(
    () =>
      new ScriptsStore(
        () => new ScriptRuntime(browserIo(link, session.panel(SCRIPTS_PANEL))),
      ),
    [link, session],
  );
  useEffect(() => () => scripts.dispose(), [scripts]);
  const userNodes = shown?.userNodes ?? NO_SCRIPTS;
  useEffect(() => scripts.replace(userNodes), [scripts, userNodes]);
  useEffect(
    () => scripts.setGlobals(shown?.globalVariables ?? NO_VARIABLES),
    [scripts, shown?.globalVariables],
  );
  scripts.onChange = (next) => {
    if (!shownId) return;
    store.change(shownId, (d) => {
      const { userNodes: _, ...rest } = d;
      return Object.keys(next).length > 0
        ? { ...rest, userNodes: { ...next } }
        : rest;
    });
  };

  const placedRef = useRef<Placed | null>(null);
  const cursorRef = useRef<PlotCursor | null>(null);
  const momentRef = useRef<HTMLSpanElement>(null);
  const plots = useMemo(
    () => new Plots(viewRef, pointerRef),
    [viewRef, pointerRef],
  );

  const panelDashboard = useRef<PanelDashboardHandle>(null);
  useImperativeHandle(
    ref,
    () => ({
      showTopic(topic: string) {
        const now = layoutRef.current;
        // Where "Add panel" puts one: beside the largest panel.
        const spot = spotFor(placedRef.current, null);
        const next = showTopic(now, topic, spot.near, randomId, spot.zone);
        panelDashboard.current?.change(next.layout, next.id);
      },
      openDropped(dropped: Dropped) {
        panelDashboard.current?.openDropped(dropped);
      },
    }),
    [],
  );

  const marked = useMemo(() => shownTopics(layout), [layout]);
  useEffect(() => onShownTopics(marked), [marked, onShownTopics]);
  const drawnPaths = useMemo(() => plottedPaths(layout), [layout]);
  useEffect(() => onPlotted?.(drawnPaths), [drawnPaths, onPlotted]);

  // ── Choosing panels ─────────────────────────────────────────────────────────────
  // "Add panel" opens the dashboard's own menu. The bridge's own Plot and Raw Messages,
  // which dashboards made before the registry drew them still hold, are changed with
  // the picker they were made with.
  const addButton = useRef<HTMLButtonElement>(null);
  const [editing, setEditing] = useState<Panel | null>(null);
  const [anchor, setAnchor] = useState<Element | null>(null);
  const [pickerTopics, setPickerTopics] = useState<BridgeTopic[]>([]);
  useEffect(() => {
    if (!editing) return;
    link
      .sourceTopics()
      .then(setPickerTopics)
      .catch(() => {});
  }, [link, editing]);
  const openEdit = (panel: Panel) => {
    const tab = document.querySelector(
      `[role=tab][data-panel-id="${CSS.escape(panel.id)}"]`,
    );
    setAnchor(tab ?? addButton.current);
    setEditing(panel);
  };
  const onChosen = (chosen: LiveChosen) => {
    if (!editing) return;
    const id = editing.id;
    changeLayout(
      changePanel(layoutRef.current, id, () => ({ ...chosen, id }) as Panel),
    );
  };

  const freshName = (base: string) => {
    const taken = new Set(state.dashboards.map((d) => d.name));
    if (!taken.has(base)) return base;
    for (let n = 2; ; n++) {
      const name = `${base} ${n}`;
      if (!taken.has(name)) return name;
    }
  };

  // ── Foxglove layouts, in and out ────────────────────────────────────────────────
  const layoutFile = useRef<HTMLInputElement>(null);
  /** The layout last opened, and what of it this app does not show, until dismissed. */
  const [imported, setImported] = useState<{
    name: string;
    unshown: string[];
  } | null>(null);
  const importLayout = async (file: File) => {
    try {
      const text = await file.text();
      const named = freshName(
        file.name
          .replace(/\.json$/i, "")
          .trim()
          .slice(0, LONGEST_NAME) || "Foxglove layout",
      );
      const id = `d-${randomId().slice(0, 12)}`;
      const answer = await link.importLayout(name, id, named, text, true);
      await store.refresh();
      // Panels of types this app does not draw yet keep their tiles; say so too.
      const opened = store.current().dashboards.find((d) => d.id === id);
      const later = new Map<string, number>();
      for (const panel of panelsOf(opened?.layout ?? null)) {
        if (panel.kind !== "panel" || findDefinition(PANELS, panel.type))
          continue;
        const title = titleOf(PANELS, panel.type);
        later.set(title, (later.get(title) ?? 0) + 1);
      }
      const notDrawn =
        later.size === 0
          ? []
          : [
              `${[...later].map(([title, n]) => (n > 1 ? `${title} ×${n}` : title)).join(", ")}, not drawn yet; their settings are kept and exported`,
            ];
      setImported({ name: named, unshown: [...answer.unshown, ...notDrawn] });
    } catch (error) {
      onError(
        `Could not open ${file.name}: ${error instanceof Error ? error.message : String(error)}`,
      );
    }
  };
  const exportLayout = async () => {
    if (!shown) return;
    try {
      const text = await link.exportLayout(name, shown);
      await saveText(`${shown.name}.json`, text, LAYOUT_FILE);
    } catch (error) {
      onError(error instanceof Error ? error.message : String(error));
    }
  };

  const plottedIds = useMemo(() => [...idByName.values()], [idByName]);
  const source = useMemo(
    () => ({ kind: PANEL_SOURCE[kind ?? "foxglove"], name, compared }),
    [kind, name, compared],
  );

  const renderPanel = (panel: Panel) => {
    switch (panel.kind) {
      case "raw_messages":
        return (
          <RawMessagesPanel data={dataFor(panel.id)} topic={panel.topic} />
        );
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
            This source's dashboard shows raw messages and plots.
          </p>
        );
    }
  };

  const bar = (
    <>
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
          onRename={(next) => {
            if (shownId) store.change(shownId, (d) => ({ ...d, name: next }));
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
          onImport={() => layoutFile.current?.click()}
          onExport={() => void exportLayout()}
        />
      )}
      <input
        ref={layoutFile}
        type="file"
        accept=".json,application/json"
        hidden
        data-testid="layout-file"
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) void importLayout(file);
        }}
      />
      <button
        ref={addButton}
        type="button"
        // WebKit tabs only to fields unless macOS's keyboard navigation is on.
        tabIndex={0}
        data-testid="add-panel"
        disabled={!shown}
        onClick={(event) =>
          panelDashboard.current?.openMenu(
            addButton.current,
            event.detail === 0,
          )
        }
        className={clsx(
          PILL_BUTTON,
          HAIRLINE,
          "gap-1 pr-3 pl-2 text-zinc-700 hover:bg-zinc-50 disabled:opacity-40 @max-[60rem]/bar:px-2",
        )}
      >
        <PlusIcon className="size-3.5" />
        {/* Only the plus in a narrow source bar (`live-page.tsx`). */}
        <span className="@max-[60rem]/bar:sr-only">Add panel</span>
      </button>
      {shown && (
        <VariablesPopover
          variables={shown.globalVariables ?? NO_VARIABLES}
          onChange={changeVariables}
        />
      )}
      {state.problem && (
        <span className="min-w-0 truncate text-[13px] text-zinc-500">
          {state.problem}
        </span>
      )}
    </>
  );

  return (
    <>
      {controls && createPortal(bar, controls)}
      {imported && (
        <ImportedNote
          name={imported.name}
          unshown={imported.unshown}
          onDismiss={() => setImported(null)}
        />
      )}
      {state.ready && state.dashboards.length === 0 ? (
        <div className="grid flex-1 place-items-center">
          <p className="text-[13px] text-zinc-500">Making a dashboard…</p>
        </div>
      ) : (
        <PanelDashboard
          handle={panelDashboard}
          dashboardId={shownId}
          source={source}
          link={link}
          data={dataFor}
          moment={session.moment}
          extra={BRIDGE_PANELS}
          layout={layout}
          onLayout={changeLayout}
          variables={shown?.globalVariables ?? NO_VARIABLES}
          onVariables={changeVariables}
          scripts={scripts}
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
        />
      )}
      {strip && plottedIds.length > 0 && (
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
      )}
      <LivePicker
        link={link}
        editing={editing}
        anchor={anchor}
        topics={pickerTopics}
        onClose={() => setEditing(null)}
        onChosen={onChosen}
      />
    </>
  );
});

/**
 * Said once a Foxglove layout is opened: what of it this app does not show, so nothing
 * is missed silently; kept until dismissed.
 */
function ImportedNote({
  name,
  unshown,
  onDismiss,
}: {
  name: string;
  unshown: readonly string[];
  onDismiss: () => void;
}) {
  return (
    <div
      data-testid="layout-imported"
      className="flex shrink-0 items-start gap-3 border-b border-zinc-100 px-4 py-2 text-[13px]"
    >
      <div className="min-w-0 flex-1">
        <p className="text-zinc-900">
          Opened {name}
          {unshown.length === 0 ? ", all of it shown." : "."}
        </p>
        {unshown.length > 0 && (
          <ul className="mt-0.5 text-zinc-500">
            {unshown.map((line) => (
              <li key={line} className="text-pretty">
                Not shown: {line}
              </li>
            ))}
          </ul>
        )}
      </div>
      <button
        type="button"
        aria-label="Dismiss"
        title="Dismiss"
        onClick={onDismiss}
        className={ICON_BUTTON}
      >
        <XIcon className="size-3.5" />
      </button>
    </div>
  );
}
