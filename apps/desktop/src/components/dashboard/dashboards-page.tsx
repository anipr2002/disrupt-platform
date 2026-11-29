"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { offeredDashboard } from "@/lib/dashboard/default";
import {
  addPanel,
  changePanel,
  type Dashboard,
  findPanel,
  LONGEST_NAME,
  type Node,
  type Panel,
  type Placed,
  panelsOf,
  removePanel,
} from "@/lib/dashboard/layout";
import { freshPanelId, type Offer, panelTitle } from "@/lib/dashboard/panels";
import { DashboardStore } from "@/lib/dashboard/store";
import {
  type CellOffer,
  cellTitle,
  INDICATORS,
  indicatorsOf,
  LIDAR,
  namesSetting,
  RADAR,
  radarsOf,
  textSetting,
} from "@/lib/dashboard/workbench";
import type {
  DataLink,
  MachineResource,
  MachineStatus,
  SignalInfo,
} from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import type {
  DashboardCommand,
  DashboardsShown,
} from "@/lib/workbench/command-palette";
import { controllableOf } from "@/lib/workbench/controls";
import { useMachineParts } from "@/lib/workbench/use-machine-parts";
import { PlusIcon } from "../icons/bulk.generated";
import { TimeStrip } from "../scene/time-strip";
import { CameraTile } from "../trace-panel/camera-panel";
import { LogPanel } from "../trace-panel/log-panel";
import type { View } from "../trace-panel/view";
import { FOCUS, HAIRLINE, PILL_BUTTON } from "../ui/styles";
import { ComponentControls } from "../workbench/control-panel";
import { DashboardGrid } from "./grid";
import { IndicatorsPanel } from "./indicators-panel";
import { LidarPanel } from "./lidar-panel";
import { type Chosen, PanelPicker, type Picking } from "./picker";
import { PlotPanel, Plots, PlotsLayer } from "./plots";
import { RadarPanel } from "./radar-panel";
import { ReadingsPanel } from "./readings-panel";
import { DashboardSwitcher } from "./switcher";

/** three.js is fetched the first time a dashboard shows a Scene. */
const ScenePanel = dynamic(
  () => import("./scene-panel").then((scene) => scene.ScenePanel),
  { ssr: false, loading: () => <div className="size-full" /> },
);

/** How often the engine is asked whether a dashboard changed, as an agent may change one. */
const ASK_EVERY_MS = 1000;
/** How long to wait for a machine's signals before offering it a dashboard anyway. */
const OFFER_WAIT_MS = 3000;
/** Most signals the strip of time asks about to learn how far back the engine holds. */
const STRIP_SIGNALS = 64;
/** How often the engine is asked which cameras give point clouds. */
const CLOUDS_EVERY_MS = 5000;

const randomId = () => crypto.randomUUID().replaceAll("-", "");

interface Props {
  /** The engine, live or a recording played back, for what panels show. */
  link: DataLink;
  /** The live engine, where dashboards are kept. */
  storeLink: DataLink;
  /** The address of the machine whose dashboards these are. */
  machine: string;
  /** The machine connected; null while a recording plays back. */
  status: MachineStatus | null;
  signals: readonly SignalInfo[];
  playback: boolean;
  /** Whether the machine has a scene. */
  framed: boolean;
  /** Changes when the machine's frame system does. */
  revision: number | null;
  cameras: readonly string[];
  logged: boolean;
  /** Counts the presses of Stop, for the controls. */
  stops: number;
  cursorRef: React.RefObject<PlotCursor | null>;
  viewRef: React.RefObject<View>;
  onError: (message: string) => void;
  mac: boolean;
  /** Told what the palette may offer here, as it changes. */
  onShown: (shown: DashboardsShown | null) => void;
  /** Where the palette's commands for this page are put. */
  commandsRef: React.RefObject<((does: DashboardCommand) => void) | null>;
}

/**
 * Dashboards: pages of panels a person tiles for a machine (Scenes, plots, cameras,
 * controls, the log, readings) and switches between. Every panel follows one moment,
 * the strip of time's along the bottom, which moves the same view as the timeline and
 * the Scene; while the pointer is over a plot, they follow the moment under it.
 *
 * A machine opened here for the first time is offered a dashboard made from what it
 * has. Dashboards are kept by the engine, per machine, so they outlast the app and an
 * agent can read and write them; one an agent writes shows up here within a second.
 */
export function DashboardsPage({
  link,
  storeLink,
  machine,
  status,
  signals,
  playback,
  framed,
  revision,
  cameras,
  logged,
  stops,
  cursorRef,
  viewRef,
  onError,
  mac,
  onShown,
  commandsRef,
}: Props) {
  const store = useMemo(
    () => new DashboardStore(storeLink, machine),
    [storeLink, machine],
  );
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

  const resources: readonly MachineResource[] = playback
    ? []
    : (status?.resources ?? []);
  const drivable = useMemo(
    () =>
      playback || status?.state !== "connected"
        ? []
        : controllableOf(resources).map((r) => r.name),
    [playback, status?.state, resources],
  );
  const offer: Offer = useMemo(
    () => ({
      framed,
      cameras,
      drivable,
      logged,
      signals: signals.length > 0,
    }),
    [framed, cameras, drivable, logged, signals.length],
  );

  // The cameras that give point clouds, for a lidar's scan; known once asked.
  const [clouds, setClouds] = useState<string[] | null>(null);
  useEffect(() => {
    let current = true;
    const ask = () => {
      link
        .clouds()
        .then((names) => {
          if (!current) return;
          setClouds((now) =>
            now && now.join("\n") === names.join("\n") ? now : names,
          );
        })
        .catch(() => {
          if (current) setClouds((now) => now ?? []);
        });
    };
    ask();
    const timer = setInterval(ask, CLOUDS_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link]);
  const cell: CellOffer = useMemo(
    () => ({
      radars: radarsOf(signals),
      clouds: clouds ?? [],
      indicators: indicatorsOf(signals),
    }),
    [signals, clouds],
  );

  // A machine with no dashboard is offered one made from what it has, once that is
  // known, or after a little while without knowing.
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setWaited(true), OFFER_WAIT_MS);
    return () => clearTimeout(timer);
  }, []);
  const offering = useRef(false);
  const framesRead = (status?.frames ?? null) !== null;
  useEffect(() => {
    if (!state.ready || state.dashboards.length > 0) {
      offering.current = false;
      return;
    }
    // What it has is known once its signals have come in, its frames been read and
    // its cameras asked whether they give point clouds.
    const known =
      signals.length > 0 && (playback || framesRead) && clouds !== null;
    if (offering.current || (!known && !waited)) return;
    offering.current = true;
    void store.create(
      offeredDashboard(`d-${randomId().slice(0, 12)}`, {
        resources: playback ? [] : resources,
        signals,
        framed,
        clouds: clouds ?? [],
      }),
    );
  }, [
    clouds,
    state.ready,
    state.dashboards.length,
    signals,
    waited,
    framed,
    resources,
    playback,
    framesRead,
    store,
  ]);

  const [focused, setFocused] = useState<string | null>(null);
  const [maximised, setMaximised] = useState<string | null>(null);
  // Another dashboard starts with nothing maximised.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new dashboard is what resets it
  useEffect(() => {
    setMaximised(null);
    setFocused(null);
  }, [shownId]);
  // A panel that went, by a close or an agent, takes the focus and the page with it.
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

  const placedRef = useRef<Placed | null>(null);
  const pointerRef = useRef<bigint | null>(null);
  const plots = useMemo(() => new Plots(viewRef, pointerRef), [viewRef]);
  const idByName = useMemo(
    () => new Map(signals.map((s) => [s.name, s.id])),
    [signals],
  );

  // ── Choosing panels ─────────────────────────────────────────────────────────────
  const [picking, setPicking] = useState<Picking | null>(null);
  const [anchor, setAnchor] = useState<Element | null>(null);
  const [instant, setInstant] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const openAdd = useCallback((fromKeys: boolean) => {
    setAnchor(addButton.current);
    setInstant(fromKeys);
    setPicking({ kind: "add" });
  }, []);
  const openEdit = useCallback((panel: Panel) => {
    const tab = document.querySelector(
      `[role=tab][data-panel-id="${CSS.escape(panel.id)}"]`,
    );
    setAnchor(tab ?? addButton.current);
    setInstant(false);
    setPicking({ kind: "edit", panel });
  }, []);

  const onChosen = (chosen: Chosen) => {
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
    // Beside the panel the keyboard is in, along its longer side.
    const near = focused && findPanel(now, focused) ? focused : null;
    const rect = near ? placedRef.current?.panels.get(near) : undefined;
    const zone = rect && rect.height > rect.width ? "bottom" : "right";
    changeLayout(addPanel(now, panel, near, zone));
    setFocused(panel.id);
  };

  const closePanel = useCallback(
    (id: string) => {
      changeLayout(removePanel(layoutRef.current, id));
    },
    [changeLayout],
  );

  // ── Dashboards ──────────────────────────────────────────────────────────────────
  const freshName = (base: string) => {
    const taken = new Set(state.dashboards.map((d) => d.name));
    if (!taken.has(base)) return base;
    for (let n = 2; ; n++) {
      const name = `${base} ${n}`;
      if (!taken.has(name)) return name;
    }
  };
  const newDashboard = () =>
    void store.create({
      id: `d-${randomId().slice(0, 12)}`,
      name: freshName("Dashboard"),
      layout: null,
    });
  const duplicate = () => {
    if (!shown) return;
    void store.create({
      ...structuredClone(shown),
      id: `d-${randomId().slice(0, 12)}`,
      name: freshName(`${shown.name} copy`.slice(0, LONGEST_NAME)),
    });
  };

  // ── The palette ─────────────────────────────────────────────────────────────────
  const focusedPanel = focused ? findPanel(layout, focused) : undefined;
  const paletteKey = JSON.stringify([
    state.dashboards.map((d) => [d.id, d.name]),
    shownId,
    focusedPanel ? panelTitle(focusedPanel) : null,
    maximised !== null,
  ]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when what the palette offers changed
  useEffect(() => {
    onShown({
      dashboards: state.dashboards.map(({ id, name }) => ({ id, name })),
      shown: shownId,
      focused: focusedPanel ? panelTitle(focusedPanel) : null,
      maximised: maximised !== null,
    });
  }, [paletteKey, onShown]);
  useEffect(() => () => onShown(null), [onShown]);
  commandsRef.current = (does: DashboardCommand) => {
    switch (does.kind) {
      case "add-panel":
        openAdd(true);
        break;
      case "new":
        newDashboard();
        break;
      case "show":
        void store.show(does.id);
        break;
      case "maximise":
        if (focused) setMaximised(maximised === focused ? null : focused);
        break;
      case "close-panel":
        if (focused) closePanel(focused);
        break;
    }
  };
  useEffect(
    () => () => {
      commandsRef.current = null;
    },
    [commandsRef],
  );

  const partOf = useMachineParts(playback ? null : storeLink, status);

  // The plotted signals first, so the strip's moment is theirs. Joined, so a resize,
  // which changes the tree and not what is plotted, does not start the strip again.
  const plottedKey = panelsOf(layout)
    .flatMap((p) =>
      p.kind === "plot" || p.kind === "readings" ? p.signals : [],
    )
    .join("\n");
  const stripIds = useMemo(() => {
    const plotted = new Set(plottedKey.split("\n"));
    const first = signals.filter((s) => plotted.has(s.name)).map((s) => s.id);
    const rest = signals.filter((s) => !plotted.has(s.name)).map((s) => s.id);
    return [...first, ...rest].slice(0, STRIP_SIGNALS);
  }, [plottedKey, signals]);
  const momentRef = useRef<HTMLSpanElement>(null);

  const quiet = (words: string) => (
    <p className="px-3 py-2 text-[13px] text-zinc-500">{words}</p>
  );

  const renderPanel = (panel: Panel) => {
    switch (panel.kind) {
      case "scene":
        return framed ? (
          <ScenePanel
            link={link}
            signals={signals}
            cursorRef={cursorRef}
            pointerRef={pointerRef}
            playback={playback}
            revision={revision}
            orbitKey={`${machine}/${shownId}/${panel.id}`}
          />
        ) : (
          quiet("No part of this machine has a frame now.")
        );
      case "plot":
        return (
          <PlotPanel
            id={panel.id}
            signals={panel.signals}
            plots={plots}
            known={(name) => idByName.has(name)}
            onChoose={() => openEdit(panel)}
          />
        );
      case "camera":
        return cameras.includes(panel.camera) ? (
          <CameraTile
            link={link}
            camera={panel.camera}
            named={false}
            windowRef={cursorRef}
            pointerRef={pointerRef}
            playback={playback}
            fill
          />
        ) : (
          quiet(`${panel.camera} is not on this machine now.`)
        );
      case "control": {
        if (playback)
          return quiet(
            "A recording plays back here, so nothing can be driven.",
          );
        const component = resources.find((r) => r.name === panel.component);
        if (!status || !component || !drivable.includes(component.name))
          return quiet(`${panel.component} cannot be driven now.`);
        return (
          <div className="size-full overflow-y-auto px-3 pt-2 pb-4 text-[13px]">
            <ComponentControls
              link={storeLink}
              component={component}
              signals={signals as SignalInfo[]}
              stops={stops}
              partOf={partOf}
              idPrefix={`dashboard-${panel.id}`}
              named={false}
            />
          </div>
        );
      }
      case "log":
        return logged ? (
          <LogPanel link={link} windowRef={cursorRef} onError={onError} fill />
        ) : (
          quiet("This app cannot reach this machine's log.")
        );
      case "readings":
        return (
          <ReadingsPanel
            link={link}
            signals={panel.signals}
            catalog={signals}
            cursorRef={cursorRef}
            pointerRef={pointerRef}
            onChoose={() => openEdit(panel)}
            onError={onError}
          />
        );
      case "raw_messages":
        return quiet(
          "A machine has no topics; a ROS bridge's dashboard shows them.",
        );
      case "panel": {
        if (panel.type === RADAR) {
          const sensor = textSetting(panel.config, "sensor");
          return cell.radars.includes(sensor) ? (
            <RadarPanel
              link={link}
              sensor={sensor}
              catalog={signals}
              cursorRef={cursorRef}
              pointerRef={pointerRef}
              onError={onError}
            />
          ) : (
            quiet(`${sensor || "This radar"} has not been read yet.`)
          );
        }
        if (panel.type === LIDAR) {
          const camera = textSetting(panel.config, "camera");
          return (clouds ?? []).includes(camera) ? (
            <LidarPanel
              link={link}
              camera={camera}
              cursorRef={cursorRef}
              pointerRef={pointerRef}
            />
          ) : (
            quiet(`${camera || "This lidar"} gives no point clouds now.`)
          );
        }
        if (panel.type === INDICATORS)
          return (
            <IndicatorsPanel
              link={link}
              signals={namesSetting(panel.config, "signals")}
              catalog={signals}
              cursorRef={cursorRef}
              pointerRef={pointerRef}
              onChoose={() => openEdit(panel)}
              onError={onError}
            />
          );
        return quiet(
          `A ${panelTitle(panel)} panel is drawn on a ROS bridge's or a recording's dashboard.`,
        );
      }
      case "tab":
        return quiet(
          "Tab panels are drawn on a ROS bridge's or a recording's dashboard.",
        );
    }
  };

  return (
    <section
      aria-label="Dashboards"
      data-testid="dashboards"
      data-shown={shownId ?? undefined}
      className="flex min-h-0 flex-1 flex-col"
    >
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-zinc-100 px-4">
        {state.dashboards.length > 0 && (
          <DashboardSwitcher
            dashboards={state.dashboards}
            shown={shown}
            onShow={(id) => void store.show(id)}
            onNew={newDashboard}
            onRename={(name) => {
              if (shownId) store.change(shownId, (d) => ({ ...d, name }));
            }}
            onDuplicate={duplicate}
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
        {!state.kept && state.ready && (
          <span className="text-[13px] text-zinc-400">
            Kept only while this page is open: this engine keeps no dashboards.
          </span>
        )}
        {state.problem && (
          <span
            data-testid="dashboard-problem"
            className="min-w-0 truncate text-[13px] text-red-600"
          >
            {state.problem}
          </span>
        )}
      </div>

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
            panel.kind !== "scene" &&
            panel.kind !== "log" &&
            panel.kind !== "tab" &&
            (panel.kind !== "panel" || cellTitle(panel.type) !== null)
          }
          onClose={closePanel}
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
              <div className="flex flex-col items-center gap-3">
                <p className="text-[13px] text-zinc-500">No panels yet.</p>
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
          signalIds={stripIds}
          viewRef={viewRef}
          cursorRef={cursorRef}
          momentRef={momentRef}
          playback={playback}
        />
      </div>

      <PanelPicker
        picking={picking}
        anchor={anchor}
        onClose={() => setPicking(null)}
        onChosen={onChosen}
        offer={offer}
        cell={cell}
        layout={layout}
        catalog={signals}
        instant={instant}
      />
    </section>
  );
}

export type { Dashboard };
