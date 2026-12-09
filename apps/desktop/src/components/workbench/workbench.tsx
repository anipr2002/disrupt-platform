"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  DEFAULT_SPAN_NS,
  TracePanel,
} from "@/components/trace-panel/trace-panel";
import type { View } from "@/components/trace-panel/view";
import type {
  AgentCall,
  RecordingFile,
  SignalInfo,
} from "@/lib/datalink/client";
import { useDroppedFiles } from "@/lib/live/open-files";
import type { Opening } from "@/lib/live/opening";
import { keepRecordingFrom } from "@/lib/live/platform";
import { keepHomeWay, sourceKey, sourceTitle } from "@/lib/live/recent-bridges";
import { useBridge } from "@/lib/live/use-bridge";
import type { PlotCursor } from "@/lib/scene/moment";
import { meshSetsOf } from "@/lib/scene/robot-meshes";
import { useBaseChoices } from "@/lib/scene/use-base-choices";
import { useDrawnSomething } from "@/lib/scene/use-drawn";
import { useRecordedFrames } from "@/lib/scene/use-recorded-frames";
import { holdShown } from "@/lib/workbench/agents";
import { isAssistantKey } from "@/lib/workbench/assistant";
import { onAskAbout } from "@/lib/workbench/assistant-slice";
import { isCamera } from "@/lib/workbench/camera";
import {
  type DashboardCommand,
  type DashboardsShown,
  type LiveCommand,
  type LiveShown,
  type PaletteItem,
  type PaletteState,
  type RecentSource,
  runCommand,
} from "@/lib/workbench/command-palette";
import {
  controllableOf,
  pacedArms,
  readOnlyArms,
} from "@/lib/workbench/controls";
import {
  type FindState,
  NOTHING_SOUGHT,
  type PlayFrom,
} from "@/lib/workbench/find";
import {
  failingComponents,
  failingCount,
  failingWords,
} from "@/lib/workbench/health";
import {
  defaultLayout,
  type Layout,
  parseLayout,
  serializeLayout,
  showSignal,
  toggleSignal,
} from "@/lib/workbench/layout";
import {
  componentsOf,
  DEMO_SOURCE,
  describeMachine,
  kindOf,
  layoutKeyFor,
  machineFiles,
  signalsFrom,
  stopOffered,
  viewedSource,
} from "@/lib/workbench/machine";
import { recordingTitle as recordingTitleOf } from "@/lib/workbench/recordings";
import {
  isMachinePage,
  type MachinePage,
  ROUTE_TITLES,
  type Route,
  viamPagesShown,
  washed,
} from "@/lib/workbench/route";
import { addShellProblem, isShellKey } from "@/lib/workbench/shell";
import {
  openMachine,
  shownPage,
  sidebarSections,
} from "@/lib/workbench/sidebar";
import {
  isSidebarKey,
  parseSidebarChoice,
  SIDEBAR_KEY,
  type SidebarChoice,
  sidebarSize,
  toggledSidebar,
  WIDE_QUERY,
} from "@/lib/workbench/sidebar-size";
import {
  isToggleListKey,
  parseListShown,
  serializeListShown,
} from "@/lib/workbench/signal-list-toggle";
import { restartHeld } from "@/lib/workbench/updates";
import { useAgents } from "@/lib/workbench/use-agents";
import { useEngine } from "@/lib/workbench/use-engine";
import { useMachine } from "@/lib/workbench/use-machine";
import { useMadeMachines } from "@/lib/workbench/use-made-machines";
import { usePlayback, useRecordings } from "@/lib/workbench/use-recordings";
import { useRoute } from "@/lib/workbench/use-route";
import { useUpdates } from "@/lib/workbench/use-updates";
import { AskSparkleIcon } from "../icons/ask-sparkle";
import { SquareListIcon } from "../icons/bulk/square-list";
import { FileDrop } from "../live/file-drop";
import { RecordingLoader } from "../live/recording-loader";
import { ScenePage } from "../scene/scene-page";
import { BrandMark } from "../ui/brand-mark";
import {
  LEAST_BESIDE_BAR_PX,
  type PanelMotion,
  SidePanel,
} from "../ui/side-panel";
import { FOCUS, ICON_BUTTON, PILL_BUTTON } from "../ui/styles";
import { AgentRequests } from "./agent-requests";
import { AgentsPage } from "./agents-page";
import { ASSISTANT_PANEL_ID, AssistantPanel } from "./assistant-panel";
import { CommandPalette } from "./command-palette";
import { ConfigPanel } from "./config-panel";
import { ConnectPage } from "./connect-page";
import { ControlPanel } from "./control-panel";
import { EpisodeStatus } from "./episode-status";
import { LaunchScreen } from "./launch-screen";
import { LogsPage } from "./logs-page";
import { MachineMenu } from "./machine-menu";
import { MachinesPage } from "./machines-page";
import { Page } from "./page";
import { PlaybackBar } from "./playback-bar";
import { RecordButton } from "./record-button";
import { RecordingsPage } from "./recordings-page";
import { SHELL_DRAWER_ID, ShellDrawer } from "./shell-drawer";
import { ShortcutsSheet } from "./shortcuts-sheet";
import { Sidebar } from "./sidebar";
import { SIGNAL_LIST_ID, SignalList } from "./signal-list";
import { StopButton } from "./stop-button";
import { TuningPanel } from "./tuning-panel";
import { UpdateLine } from "./update-line";

/**
 * The machine's pages drawn beside its plots, which they share; the rest, the Scene
 * among them, take the whole width.
 */
const BESIDE_PLOTS = new Set<MachinePage>([
  "timeline",
  "control",
  "tuning",
  "configure",
]);

/** Fetched the first time Dashboards is shown, so the other pages do not carry it. */
const DashboardsPage = dynamic(
  () =>
    import("../dashboard/dashboards-page").then((page) => page.DashboardsPage),
  { ssr: false, loading: () => <div className="flex-1" /> },
);

/** Fetched the first time a ROS bridge is shown, so the other pages do not carry it. */
const LivePage = dynamic(
  () => import("../live/live-page").then((page) => page.LivePage),
  { ssr: false, loading: () => <div className="flex-1" /> },
);

/** Where the choice to hide the signal list is kept between runs. */
const LIST_KEY = "disrupt.signal-list.v1";

/** No agent call waiting on the operator, kept as one array so nothing redraws. */
const NO_CALLS: readonly AgentCall[] = [];

/** The button that shows the assistant, after Serena's "Ask AI": rounded, with a 40 px press area. */
const ASK_BUTTON = `relative flex h-7 shrink-0 items-center gap-1.5 rounded-xl px-3 text-[13px] font-medium whitespace-nowrap transition-[background-color,color,scale] duration-150 ease-out-strong after:absolute after:inset-x-0 after:-inset-y-1.5 active:scale-[0.97] motion-reduce:transition-none motion-reduce:active:scale-100 ${FOCUS}`;

/**
 * The whole window: the sidebar down the left, and beside it the place it leads to.
 * The app opens on its machines. Most of a machine's pages share one set of plots and
 * differ in what sits beside them: the signal list on the timeline, the controls on
 * Control, a motor's loop on Tuning, the configuration file on Configure. Scene, Logs
 * and Connect take the whole width; Scene shares the plots' place in time. Stop and
 * the command palette stay in the same corner on every page.
 */
export function Workbench() {
  const [engine, fail] = useEngine();
  const live = engine.status === "live" ? engine : null;
  const machine = useMachine(live?.link ?? null, live?.signals ?? null, fail);
  const agents = useAgents(live?.link ?? null, fail);
  const recordings = useRecordings(live?.link ?? null, fail);
  const made = useMadeMachines(live?.link ?? null);
  const bridge = useBridge(live?.link ?? null, fail);
  // A new release of the app, downloaded; it installs only on the person's word, and
  // never while Stop is on screen for something that can move.
  const updates = useUpdates();
  const [route, go] = useRoute();
  // Recordings dropped anywhere on the window open as the source, as in Foxglove.
  useDroppedFiles((paths) => {
    bridge
      .openFiles(paths)
      .then(() => go("live"))
      .catch((error: unknown) =>
        fail(error instanceof Error ? error.message : String(error)),
      );
  });

  // A recording being played back takes the place of the live view; the machine
  // stays connected, and Stop still reaches it.
  const [played, setPlayedFile] = useState<RecordingFile | null>(null);
  const playback = usePlayback(played);
  // One of the app's own recordings being opened, for the loading screen as any other
  // recording is: from the press until the engine has it open, or says why not.
  const [playedOpening, setPlayedOpening] = useState<Opening | null>(null);
  useEffect(() => {
    setPlayedOpening(
      played
        ? {
            name: recordingTitleOf(played),
            startedMs: performance.now(),
            openedMs: null,
          }
        : null,
    );
  }, [played]);
  const playedOpen = playback !== null && playback.state !== "opening";
  useEffect(() => {
    if (!playedOpen) return;
    setPlayedOpening((current) =>
      current && current.openedMs === null
        ? { ...current, openedMs: performance.now() }
        : current,
    );
  }, [playedOpen]);
  // Why the recording stopped playing, such as its link closing.
  const [playProblem, setPlayProblem] = useState<string | null>(null);
  // The episode a recording was opened at, for the plots to go to.
  const [goTo, setGoTo] = useState<(PlayFrom & { nonce: number }) | null>(null);
  const setPlayed = useCallback(
    (file: RecordingFile | null, from?: PlayFrom) => {
      setPlayProblem(null);
      setPlayedFile(file);
      setGoTo(file && from ? { ...from, nonce: Date.now() } : null);
      setToPlot((file && from?.signal) || null);
    },
    [],
  );
  // The signal a search found the stretch in, until it has been made sure of a plot.
  const [toPlot, setToPlot] = useState<string | null>(null);
  // What the Recordings page was last asked to find, kept while one is played back.
  const [sought, setSought] = useState<FindState>(NOTHING_SOUGHT);
  const replay = playback?.state === "open" ? playback : null;

  const status = machine.status;
  const updateHeld = restartHeld(status, bridge.status);
  const updateReady =
    updates.state.kind === "ready" && !updateHeld
      ? updates.state.version
      : null;
  // Kept the same list while the arms it names are, so the Scene is not told anew.
  const readOnlyKey = readOnlyArms(status?.resources ?? []).join("\n");
  const readOnly = useMemo(
    () => (readOnlyKey ? readOnlyKey.split("\n") : []),
    [readOnlyKey],
  );
  // Kept the same list while the components it names are, so sets are not fetched anew.
  const meshesKey = meshSetsOf(status?.resources ?? [])
    .map((pair) => pair.join("\t"))
    .join("\n");
  const meshes = useMemo(
    () =>
      meshesKey
        ? meshesKey
            .split("\n")
            .map((line) => line.split("\t") as [string, string])
        : [],
    [meshesKey],
  );
  const pacedKey = pacedArms(status?.resources ?? []).join("\n");
  const paced = useMemo(
    () => (pacedKey ? pacedKey.split("\n") : []),
    [pacedKey],
  );
  // Components viam-server could not start, which Control lists with why.
  const failed = played ? [] : failingComponents(status?.health ?? null);
  // There is something to control: connected, with a component, each of which takes
  // at least a DoCommand, or one that failed to start, to say why it cannot.
  const drivable =
    !played &&
    status?.state === "connected" &&
    (controllableOf(status.resources).length > 0 || failed.length > 0);
  // The configuration of a machine this app ran.
  const ran = played ? null : (status?.run ?? null);
  // The cameras whose pictures can be shown beside the plots: a recording's, or the
  // machine's. Joined, so a new list with the same names changes nothing.
  const cameraNames = replay
    ? replay.cameras.join("\n")
    : !played && status?.state === "connected"
      ? status.resources
          .filter(isCamera)
          .map((resource) => resource.name)
          .sort()
          .join("\n")
      : "";
  const cameras = useMemo(
    () => (cameraNames === "" ? [] : cameraNames.split("\n")),
    [cameraNames],
  );
  // A log and a configuration: of a machine this app runs, or served by Disrupt's
  // access service on the machine.
  const files = machineFiles(played ? null : status);
  const configurable = files.config;
  // The motors of a machine this app runs, whose loops' gains are in its file.
  const motorNames =
    ran !== null && status?.state === "connected"
      ? componentsOf(status.resources)
          .filter((component) => kindOf(component.api) === "motor")
          .map((component) => component.name)
          .join("\n")
      : "";
  const motors = useMemo(
    () => (motorNames === "" ? [] : motorNames.split("\n")),
    [motorNames],
  );
  const tunable = motors.length > 0;
  // A recording played back has the log of the machine it recorded, if any.
  const logged = played !== null || files.log;
  const reachable =
    !played &&
    status !== null &&
    status.state !== "idle" &&
    status.address !== null;
  // Parts with frames, so there is a scene to show: the machine's now, or the one a
  // recording kept.
  const frames = played ? null : (status?.frames ?? null);
  const recordedFrames = useRecordedFrames(replay?.link ?? null);
  // What the person chose places each rover, told to the engine on every connection.
  const chooseBase = useBaseChoices(live?.link ?? null, status);
  // Programs drawing with Viam's visualizer client give a machine a scene of its own.
  const drawnSomething = useDrawnSomething(
    played || status?.state !== "connected" ? null : (live?.link ?? null),
  );
  const framed = played
    ? recordedFrames > 0
    : status?.state === "connected" &&
      ((frames !== null && frames.frames > 0) || drawnSomething);
  // Dashboards are kept by the address of the machine they are of: the one connected,
  // or the one a recording played back was made of.
  const dashboardMachine = played
    ? played.machine
    : status && status.state !== "idle"
      ? status.address
      : null;
  const dashboards = dashboardMachine !== null;
  // The pages only a Viam machine has, hidden unless the switch is on. Read after
  // the first paint, as the address is, so the static page matches it.
  const [viamPages, setViamPages] = useState(false);
  useEffect(() => setViamPages(viamPagesShown()), []);
  const abilities = useMemo(
    () => ({
      drivable,
      tunable,
      logged,
      configurable,
      reachable,
      framed,
      dashboards,
      viamPages,
    }),
    [
      drivable,
      tunable,
      logged,
      configurable,
      reachable,
      framed,
      dashboards,
      viamPages,
    ],
  );
  // What the Dashboards page offers the palette while it is shown, and its commands.
  const [dashboardsShown, setDashboardsShown] =
    useState<DashboardsShown | null>(null);
  const dashboardCommands = useRef<((does: DashboardCommand) => void) | null>(
    null,
  );
  // What the live page offers the palette while it is shown, and its commands.
  const [liveShown, setLiveShown] = useState<LiveShown | null>(null);
  const liveCommands = useRef<((does: LiveCommand) => void) | null>(null);
  // Where the live page wants the search pill, in its own bar.
  const [paletteSlot, setPaletteSlot] = useState<HTMLElement | null>(null);
  const [assistantSlot, setAssistantSlot] = useState<HTMLElement | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  // Where the plots are in time, for the scene, which follows them.
  const cursorRef = useRef<PlotCursor | null>(null);
  // What the machine open now is called, when this app made it.
  const madeName =
    made.made?.machines.find((m) => m.config === status?.run?.config)?.name ??
    null;
  const open = openMachine({
    status,
    route,
    recording: played ? recordingTitleOf(played) : null,
    name: madeName,
  });
  const page: MachinePage | null = isMachinePage(route)
    ? shownPage(route, abilities)
    : null;
  const here: Route = page ?? route;
  // The Agents page says the hold itself, with its own way to end it.
  const heldShown = holdShown(agents.status) && route !== "agents";
  const recordingsKept = recordings.status?.folder != null;
  // The open machine is a fresh object each time; what it says is what matters.
  const openKind = open?.kind ?? null;
  const openTitle = open?.title ?? "";
  // The source open or being reached (a ROS bridge, rosbridge, files), which has a
  // page of its own.
  const bridgeStatus = bridge.status;
  const bridgeKey = bridgeStatus ? sourceKey(bridgeStatus) : null;
  const bridgeOpen =
    bridgeStatus !== null &&
    bridgeStatus.state !== "idle" &&
    bridgeKey !== null;
  const bridgeName = bridgeOpen
    ? sourceTitle(bridgeStatus.kind, bridgeKey ?? "")
    : null;
  const sections = useMemo(
    () =>
      sidebarSections({
        open: openKind && { kind: openKind, title: openTitle },
        abilities,
        recordings: recordingsKept,
        bridge: bridgeName,
      }),
    [openKind, openTitle, abilities, recordingsKept, bridgeName],
  );
  const places = useMemo(
    () => sections.flatMap((section) => section.entries.map((e) => e.route)),
    [sections],
  );

  // The machine asked for, once there is one; until then the demo. While playing
  // back, the machine recorded, so its plots are arranged as they are live.
  const source = played
    ? (played.machine ?? DEMO_SOURCE)
    : viewedSource(status);
  const signals = useMemo(() => {
    if (played) return replay ? replay.catalog.signals : null;
    return live ? signalsFrom(machine.signals, source) : null;
  }, [played, replay, live, machine.signals, source]);
  const shownLink = played ? (replay?.link ?? null) : (live?.link ?? null);
  // Where the plots look in time, shared with the Scene's strip of time, so going
  // between the two keeps the moment. A fresh one per machine and per recording, as
  // the plots are: a place in time on one means nothing on another.
  const timeKey = played ? `played:${played.file}` : source;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new machine or recording is what starts again
  const viewRef = useMemo<React.RefObject<View>>(
    () => ({ current: { spanNs: DEFAULT_SPAN_NS, endNs: null } }),
    [timeKey],
  );
  const [layout, changeLayout] = useLayout(source, signals);
  // A recording opened from a search shows the signal searched, whatever was plotted.
  const arranged = layout !== null;
  useEffect(() => {
    if (!toPlot || !replay || !arranged) return;
    changeLayout((current) => showSignal(current, toPlot, crypto.randomUUID()));
    setToPlot(null);
  }, [toPlot, replay, arranged, changeLayout]);

  const [mac, setMac] = useState(true);
  useEffect(() => {
    setMac(/Mac|iPhone|iPad/.test(navigator.userAgent));
  }, []);

  // Hiding the signal list gives the plots the whole window.
  const [listShown, setListShown] = useState(true);
  // How the list last moved, and on which page; going to another page moves nothing.
  const [listMotion, setListMotion] = useState<{
    motion: PanelMotion;
    page: MachinePage | null;
  }>({ motion: "instant", page: null });
  const listToggle = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    setListShown(parseListShown(localStorage.getItem(LIST_KEY)));
  }, []);

  const toggleList = useCallback(
    (motion: PanelMotion) => {
      setListMotion({ motion, page });
      setListShown((shown) => {
        localStorage.setItem(LIST_KEY, serializeListShown(!shown));
        return !shown;
      });
      // Focus inside a list that is about to vanish would be lost; keep it nearby.
      if (document.activeElement?.closest(`#${SIGNAL_LIST_ID}`)) {
        listToggle.current?.focus();
      }
    },
    [page],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (page !== "timeline" || !isToggleListKey(event, mac)) return;
      event.preventDefault();
      toggleList("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, page, toggleList]);

  const listLabel = listShown ? "Hide signal list" : "Show signal list";

  // The sidebar collapsed to its icons or not: the person's choice once made, until
  // then the window's width, which the stylesheet reads by itself.
  const [sidebarChoice, setSidebarChoice] = useState<SidebarChoice>(null);
  const [wide, setWide] = useState(true);
  useEffect(() => {
    try {
      setSidebarChoice(parseSidebarChoice(localStorage.getItem(SIDEBAR_KEY)));
    } catch {
      // No storage: the width decides, as for someone who never chose.
    }
    const query = window.matchMedia(WIDE_QUERY);
    const follow = () => setWide(query.matches);
    follow();
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, []);
  // How it last changed: it morphs only after a click; from the keyboard, the
  // palette or the saved choice on the first paint, it changes at once.
  const [sidebarMotion, setSidebarMotion] = useState<PanelMotion>("instant");
  const toggleSidebar = useCallback(
    (motion: PanelMotion = "instant") => {
      const next = toggledSidebar(sidebarChoice, wide);
      setSidebarMotion(motion);
      setSidebarChoice(next);
      try {
        localStorage.setItem(SIDEBAR_KEY, next);
      } catch {
        // Kept for this window only.
      }
    },
    [sidebarChoice, wide],
  );
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !isSidebarKey(event)) return;
      const target = event.target as HTMLElement | null;
      if (
        target?.closest(
          "input, textarea, select, [contenteditable=true], .xterm",
        )
      )
        return;
      event.preventDefault();
      toggleSidebar("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [toggleSidebar]);
  const shownSidebar = sidebarSize(sidebarChoice, wide);

  // A shell on the open machine, in a drawer under its pages. It lives while the
  // machine is open, shown or not, so going to another page keeps it.
  const shellAlive =
    live !== null && status !== null && status.state !== "idle";
  const shellOffered = shellAlive && page !== null && !played;
  const [shellShown, setShellShown] = useState(false);
  const [shellRunning, setShellRunning] = useState(false);
  const [shellFocus, setShellFocus] = useState(0);
  const shellToggle = useRef<HTMLButtonElement>(null);
  const toggleShell = useCallback(() => {
    setShellShown((shown) => {
      if (shown) {
        // Focus inside a drawer about to vanish would be lost; keep it nearby.
        if (document.activeElement?.closest(`#${SHELL_DRAWER_ID}`)) {
          shellToggle.current?.focus();
        }
      } else {
        // Opened to be typed into.
        setShellFocus((n) => n + 1);
      }
      return !shown;
    });
  }, []);
  // Another machine starts with its shell hidden: nothing is started on a machine
  // until asked for there.
  const shellMachine = shellAlive ? status.address : null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: hidden whenever the machine changes
  useEffect(() => {
    setShellShown(false);
  }, [shellMachine]);
  useEffect(() => {
    if (!shellOffered) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isShellKey(event)) return;
      event.preventDefault();
      toggleShell();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [shellOffered, toggleShell]);

  // The built-in assistant, beside whatever page is shown. Opened from the keyboard it
  // appears at once; from the pointer it slides.
  const [assistantShown, setAssistantShown] = useState(false);
  const [assistantMotion, setAssistantMotion] =
    useState<PanelMotion>("instant");
  const [assistantFocus, setAssistantFocus] = useState(0);
  const assistantToggle = useRef<HTMLButtonElement>(null);
  const toggleAssistant = useCallback((motion: PanelMotion) => {
    setAssistantMotion(motion);
    setAssistantShown((shown) => {
      if (shown) {
        if (document.activeElement?.closest(`#${ASSISTANT_PANEL_ID}`)) {
          assistantToggle.current?.focus();
        }
      } else {
        setAssistantFocus((n) => n + 1);
      }
      return !shown;
    });
  }, []);
  // A slice handed to the assistant opens it, with the box waiting for the question.
  const assistantShownRef = useRef(assistantShown);
  assistantShownRef.current = assistantShown;
  useEffect(
    () =>
      onAskAbout(() => {
        if (assistantShownRef.current) setAssistantFocus((n) => n + 1);
        else toggleAssistant("slide");
      }),
    [toggleAssistant],
  );
  useEffect(() => {
    if (!live) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !isAssistantKey(event, mac)) return;
      event.preventDefault();
      toggleAssistant("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [live, mac, toggleAssistant]);

  const [controlled, setControlled] = useState<string | null>(null);
  const [tuned, setTuned] = useState<string | null>(null);
  const control = (name: string) => {
    setControlled(name);
    go("control");
  };
  // Counts presses of Stop, so the controls stop calling an ended move running.
  const [stops, setStops] = useState(0);
  const stopAll = useCallback(async () => {
    setStops((n) => n + 1);
    try {
      return await machine.stop();
    } finally {
      // Stop held agents' moves, failed or not: show it now, not at the next poll.
      agents.refresh().catch(fail);
    }
  }, [machine.stop, agents.refresh, fail]);

  // A machine asked for on the home screen opens once it is connected, unless the
  // person has gone somewhere else in the meantime.
  const [wantOpen, setWantOpen] = useState(false);
  useEffect(() => {
    if (wantOpen && status?.state === "connected") {
      setWantOpen(false);
      go("timeline");
    }
  }, [wantOpen, status?.state, go]);
  useEffect(() => {
    if (route !== "machines") setWantOpen(false);
  }, [route]);

  const openDemo = async () => {
    setPlayed(null);
    if (status && status.state !== "idle") await machine.disconnect();
    go("timeline");
  };
  // Letting go of a machine goes back to the list of them.
  const letGo = async () => {
    await machine.disconnect();
    go("machines");
  };

  // The command palette reaches what the sidebar, the header and the popover offer.
  const home = useRef<{
    focusAddress: () => void;
    /** Shows the form to connect to a bridge or open a recording. */
    openSource: (what: "bridge" | "recording" | "server") => void;
  }>(null);
  // Making a machine, asked for from the palette, shows its form on the home screen.
  const [newAsked, setNewAsked] = useState(false);
  const canMake = made.made?.folder != null;
  const liveLink = live?.link ?? null;
  const probe = useCallback(
    (addresses: string[]) =>
      liveLink ? liveLink.probe(addresses) : Promise.resolve([]),
    [liveLink],
  );
  const usageLimits = useCallback(
    () => (liveLink ? liveLink.usageLimits() : Promise.resolve([])),
    [liveLink],
  );
  // A machine to reach on the home screen, asked for from the palette.
  const [asked, setAsked] = useState<{ to: string } | null>(null);
  const stopButton = useRef<{ stop: () => void }>(null);

  // An episode is begun from the palette and ended from there or from the header.
  const openEpisode = played ? null : (recordings.status?.episode ?? null);
  const [episodeProblem, setEpisodeProblem] = useState<string | null>(null);
  const { beginEpisode, endEpisode } = recordings;
  const changeEpisode = useCallback((work: () => Promise<unknown>) => {
    setEpisodeProblem(null);
    work().catch((error: unknown) =>
      setEpisodeProblem(error instanceof Error ? error.message : String(error)),
    );
  }, []);
  // One can be begun while a machine is being recorded; one begun can always be ended.
  const paletteEpisode = played
    ? undefined
    : openEpisode
      ? openEpisode.name
      : recordings.status?.auto
        ? null
        : undefined;
  const recentSources = useMemo<RecentSource[]>(
    () =>
      bridge.recent.map((source) => ({
        kind: source.kind,
        url: source.url,
        title: sourceTitle(source.kind, source.url),
        detail:
          source.kind === "files"
            ? "recording"
            : `${source.kind === "rosbridge" ? "rosbridge" : "foxglove_bridge"}${source.rosDistro ? `, ${source.rosDistro}` : ""}`,
      })),
    [bridge.recent],
  );
  const paletteState = useMemo<PaletteState>(
    () => ({
      status,
      recent: machine.recent,
      signals: page ? (signals ?? []) : [],
      layout: page ? layout : null,
      here,
      places,
      listShown,
      sidebar: shownSidebar,
      // Components are controlled on the Control page, so only while it is offered.
      drivable: places.includes("control"),
      playing: played !== null,
      episode: paletteEpisode,
      canMake,
      viam: viamPages,
      shell: shellOffered ? (shellShown ? "shown" : "hidden") : null,
      assistant: live ? (assistantShown ? "shown" : "hidden") : null,
      dashboards: page === "dashboards" ? dashboardsShown : null,
      live: route === "live" ? liveShown : null,
      sources: recentSources,
      update: updateReady,
      mac,
    }),
    [
      status,
      machine.recent,
      page,
      signals,
      layout,
      here,
      places,
      listShown,
      shownSidebar,
      played,
      paletteEpisode,
      canMake,
      viamPages,
      shellOffered,
      shellShown,
      live,
      assistantShown,
      dashboardsShown,
      route,
      liveShown,
      recentSources,
      updateReady,
      mac,
    ],
  );
  // Chosen from the keyboard as often as not, so no panel slides.
  // The live page's bar takes the search pill when nothing else would share the app's.
  const headerless =
    live !== null &&
    route === "live" &&
    bridgeOpen &&
    !page &&
    !stopOffered(status) &&
    !shellOffered;
  const runItem = (item: PaletteItem) =>
    runCommand(item.command, {
      control,
      changeLayout,
      connect: (to) => {
        setAsked({ to });
        go("machines");
      },
      openMachine: () => {
        // Kept first, so a home screen not shown yet opens on it.
        keepHomeWay("viam");
        go("machines");
        home.current?.focusAddress();
      },
      newMachine: () => {
        setNewAsked(true);
        go("machines");
      },
      disconnect: () => void letGo(),
      go,
      backToLive: () => setPlayed(null),
      beginEpisode: () => changeEpisode(beginEpisode),
      endEpisode: () => changeEpisode(endEpisode),
      toggleList: () => toggleList("instant"),
      toggleShell,
      toggleAssistant: () => toggleAssistant("instant"),
      toggleSidebar: () => toggleSidebar("instant"),
      stop: () => stopButton.current?.stop(),
      newId: () => crypto.randomUUID(),
      dashboard: (does) => dashboardCommands.current?.(does),
      openSource: (what) => {
        keepHomeWay(what === "bridge" ? "bridge" : "files");
        if (what !== "bridge")
          keepRecordingFrom(what === "server" ? "server" : "files");
        go("machines");
        home.current?.openSource(what);
      },
      source: (kind, url) => {
        const opening =
          kind === "files"
            ? bridge.openFiles(url.split("\n"))
            : bridge.connect(url, kind);
        opening
          .then(() => go("live"))
          .catch((error: unknown) =>
            fail(error instanceof Error ? error.message : String(error)),
          );
      },
      live: (does) => liveCommands.current?.(does),
      shortcuts: () => setShortcutsOpen(true),
      update: () => updates.restart(updateHeld),
    });

  const effectiveListMotion =
    listMotion.page === page ? listMotion.motion : "instant";

  // Shown in every page's bar: the workbench's own, or the live page's, which has one bar.
  const assistantButton = (
    <button
      tabIndex={0}
      ref={assistantToggle}
      type="button"
      data-testid="assistant-toggle"
      aria-expanded={assistantShown}
      aria-controls={ASSISTANT_PANEL_ID}
      aria-keyshortcuts={mac ? "Meta+I" : "Control+I"}
      title={`${assistantShown ? "Hide" : "Show"} the assistant (${mac ? "⌘I" : "Ctrl+I"})`}
      // A click with no detail came from Enter or Space, not the pointer.
      onClick={(event) =>
        toggleAssistant(event.detail === 0 ? "instant" : "slide")
      }
      // Serena's "Ask AI": a grey slab with a sparkle that settles into the
      // pressed surface while the panel is open, so the header always
      // says whether the column on the right is its.
      className={clsx(
        ASK_BUTTON,
        assistantShown
          ? "bg-zinc-200/80 text-zinc-900"
          : "bg-zinc-100 text-zinc-700 hover:bg-zinc-200/80 hover:text-zinc-900",
      )}
    >
      <AskSparkleIcon className="size-4 shrink-0" />
      Assistant
    </button>
  );

  return (
    // The page is an inset: a white sheet on the dark frame the sidebar and the
    // assistant stand on, so both sit outside it (the owner's ask, 2026-12-08).
    <div className="flex h-dvh bg-zinc-950 tracking-tight text-zinc-900">
      <Sidebar
        sections={sections}
        here={here}
        agents={agents.status?.connected ?? 0}
        recording={recordings.status}
        failing={
          played ? null : failingWords(failingCount(status?.health ?? null))
        }
        choice={sidebarChoice}
        size={shownSidebar}
        motion={sidebarMotion}
        onToggle={toggleSidebar}
        footer={
          updates.state.kind === "none" ? null : (
            <UpdateLine
              state={updates.state}
              held={updateHeld}
              onRestart={() => updates.restart(updateHeld)}
            />
          )
        }
      />
      <main
        data-testid="page-inset"
        className="relative isolate my-2 mr-2 flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl bg-white"
      >
        <RecordingLoader
          opening={bridge.opening ?? playedOpening}
          belowBar={stopOffered(status)}
          onDone={() => {
            bridge.doneOpening();
            setPlayedOpening(null);
          }}
        />
        {washed(here) && (
          <div
            aria-hidden
            data-testid="brand-wash"
            className="brand-wash pointer-events-none absolute inset-x-0 top-0 -z-10 h-[300px]"
          />
        )}
        {/* On the live page, a bar holding only the search pill would cost the data
          a row: the pill goes into the page's own bar instead. */}
        {headerless && paletteSlot ? (
          <>
            {createPortal(
              <CommandPalette state={paletteState} onRun={runItem} />,
              paletteSlot,
            )}
            {live &&
              assistantSlot &&
              createPortal(assistantButton, assistantSlot)}
          </>
        ) : (
          <header className="flex h-11 shrink-0 items-center gap-2 px-4">
            {/* Connect is a page with its own title; the rest are named here. */}
            {page && page !== "connect" && (
              <h1 className="sr-only">{ROUTE_TITLES[page]}</h1>
            )}
            {live && page === "timeline" && layout && (
              <button
                tabIndex={0}
                ref={listToggle}
                type="button"
                aria-label={listLabel}
                aria-expanded={listShown}
                aria-controls={SIGNAL_LIST_ID}
                aria-keyshortcuts={mac ? "Meta+B" : "Control+B"}
                title={`${listLabel} (${mac ? "⌘B" : "Ctrl+B"})`}
                // A click with no detail came from Enter or Space, not the pointer.
                onClick={(event) =>
                  toggleList(event.detail === 0 ? "instant" : "slide")
                }
                // Pulled left so the icon lines up with the list's own left edge.
                className={`-ml-1.5 ${ICON_BUTTON}`}
              >
                <SquareListIcon className="size-4" />
              </button>
            )}
            {/* Until the engine answers, the launch screen covers the window. */}
            {!live ? null : page && played ? (
              <PlaybackBar
                file={played}
                problem={
                  playback?.state === "failed" ? playback.problem : playProblem
                }
                onBack={() => setPlayed(null)}
              />
            ) : page ? (
              <MachineMenu
                status={status}
                name={madeName}
                recent={machine.recent}
                onConnect={machine.connect}
                onRun={machine.run}
                onDisconnect={letGo}
                onEditConfig={viamPages ? () => go("configure") : undefined}
                onForget={machine.forgetMachine}
                onControl={drivable && viamPages ? control : undefined}
              />
            ) : null}
            {live && page && !played && recordings.status?.auto && (
              <RecordButton status={recordings.status} controls={recordings} />
            )}
            {live && page && !played && (
              <EpisodeStatus
                open={openEpisode}
                problem={episodeProblem}
                onEnd={() => changeEpisode(endEpisode)}
              />
            )}
            <div className="ml-auto flex min-w-0 items-center gap-3">
              {live && assistantButton}
              {shellOffered && (
                <button
                  tabIndex={0}
                  ref={shellToggle}
                  type="button"
                  aria-expanded={shellShown}
                  aria-controls={SHELL_DRAWER_ID}
                  aria-keyshortcuts="Control+`"
                  title={`${shellShown ? "Hide" : "Show"} a shell on the machine (${mac ? "⌃`" : "Ctrl+`"})`}
                  onClick={toggleShell}
                  className={clsx(
                    PILL_BUTTON,
                    "gap-1.5 px-2.5",
                    shellShown
                      ? "bg-indigo-50 text-indigo-600 hover:bg-indigo-100"
                      : "text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
                  )}
                >
                  {shellRunning && (
                    <span
                      aria-hidden
                      data-testid="shell-running"
                      className="size-1.5 rounded-full bg-indigo-500"
                    />
                  )}
                  Shell
                </button>
              )}
              {live && <CommandPalette state={paletteState} onRun={runItem} />}
              {stopOffered(status) && (
                <StopButton ref={stopButton} onStop={stopAll} mac={mac} />
              )}
            </div>
          </header>
        )}
        <ShortcutsSheet
          mac={mac}
          viamPages={viamPages}
          open={shortcutsOpen}
          onOpenChange={setShortcutsOpen}
        />
        {/* Files dropped anywhere open as a recording (useDroppedFiles); every page shows where. */}
        <FileDrop />

        {live && page && BESIDE_PLOTS.has(page) && (
          <div className="flex min-h-0 flex-1">
            {shownLink && signals && layout ? (
              <>
                <SidePanel
                  name="signals"
                  open={listShown && page === "timeline"}
                  motion={effectiveListMotion}
                  side="left"
                  width="w-64"
                >
                  <SignalList
                    signals={signals}
                    layout={layout}
                    onToggle={(name) =>
                      changeLayout((current) =>
                        toggleSignal(current, name, crypto.randomUUID()),
                      )
                    }
                  />
                </SidePanel>
                {/* A fresh panel per machine and per recording: a place in time on one
                  means nothing on another. The same one across a machine's pages. */}
                <TracePanel
                  key={played ? `played:${played.file}` : source}
                  sourceName={
                    played
                      ? `${played.name}, a recording of ${played.machine ?? "the demo signals"}`
                      : source === DEMO_SOURCE
                        ? "the demo signals, made up by Disrupt"
                        : source
                  }
                  link={shownLink}
                  signals={signals}
                  layout={layout}
                  onLayout={changeLayout}
                  onError={played ? setPlayProblem : fail}
                  log={logged}
                  playback={played !== null}
                  health={!played && source !== DEMO_SOURCE}
                  episodes={
                    played !== null ||
                    (source !== DEMO_SOURCE && recordingsKept)
                  }
                  episodesKey={String(openEpisode?.episode ?? "")}
                  goTo={played ? goTo : null}
                  cameras={cameras}
                  cursorRef={cursorRef}
                  viewRef={viewRef}
                />
              </>
            ) : played ? (
              playback?.state === "opening" ? (
                <Waiting title={recordingTitleOf(played)} verb="Opening" />
              ) : (
                <div className="flex-1" />
              )
            ) : source !== DEMO_SOURCE ? (
              // The panels beside still show: a machine with nothing to read yet is
              // given its first components on Configure.
              <Waiting
                title={open?.title ?? describeMachine(status).title}
                verb={
                  status?.state === "connected" &&
                  componentsOf(status.resources).length === 0
                    ? "Nothing to read yet on"
                    : undefined
                }
              />
            ) : (
              <div className="flex-1" />
            )}
            <SidePanel
              name="config"
              open={page === "configure"}
              motion="instant"
              side="right"
              width="w-96"
            >
              {configurable && (
                <ConfigPanel
                  // A fresh panel per machine: a draft for one means nothing on another.
                  key={status?.address ?? ""}
                  link={live.link}
                  open={page === "configure"}
                  editProblem={files.editProblem}
                  health={status?.health ?? null}
                  mac={mac}
                  onClose={() => go("timeline")}
                />
              )}
            </SidePanel>
            <SidePanel
              name="tuning"
              open={page === "tuning"}
              motion="instant"
              side="right"
              width="w-80"
            >
              {tunable && (
                <TuningPanel
                  link={live.link}
                  sampling={status?.sampling ?? null}
                  editProblem={addShellProblem(files)}
                  motors={motors}
                  selected={tuned}
                  onSelect={setTuned}
                  stops={stops}
                />
              )}
            </SidePanel>
            <SidePanel
              name="control"
              open={page === "control"}
              motion="instant"
              side="right"
              width="w-80"
            >
              {status && drivable && (
                <ControlPanel
                  link={live.link}
                  status={status}
                  signals={signals ?? []}
                  selected={controlled}
                  onSelect={setControlled}
                  stops={stops}
                  failed={failed}
                />
              )}
            </SidePanel>
          </div>
        )}
        {/* Mounted only while shown, so three.js is fetched only for it. */}
        {live && page === "scene" && framed && shownLink && (
          <ScenePage
            // A fresh scene per machine and per recording.
            key={timeKey}
            link={shownLink}
            signals={signals ?? []}
            cursorRef={cursorRef}
            viewRef={viewRef}
            playback={played !== null}
            revision={frames?.revision ?? null}
            placing={frames}
            onPlaceBase={chooseBase}
            machine={
              played === null && status?.state !== "idle"
                ? (status?.address ?? null)
                : null
            }
            readOnly={readOnly}
            paced={paced}
            meshes={meshes}
          />
        )}
        {live &&
          page === "dashboards" &&
          shownLink &&
          dashboardMachine &&
          (!played || replay) && (
            <DashboardsPage
              // A fresh page per machine and per recording.
              key={timeKey}
              link={shownLink}
              storeLink={live.link}
              machine={dashboardMachine}
              status={played ? null : status}
              signals={signals ?? []}
              playback={played !== null}
              framed={framed}
              revision={played ? null : (frames?.revision ?? null)}
              cameras={cameras}
              logged={logged}
              stops={stops}
              cursorRef={cursorRef}
              viewRef={viewRef}
              onError={played ? setPlayProblem : fail}
              mac={mac}
              onShown={setDashboardsShown}
              commandsRef={dashboardCommands}
            />
          )}
        {live && page === "logs" && shownLink && (
          <LogsPage
            // A fresh search per machine and per recording.
            key={played ? `played:${played.file}` : source}
            link={shownLink}
            onError={played ? setPlayProblem : fail}
            changeable={!played && files.config && files.editProblem === null}
          />
        )}
        {live && page === "connect" && status && (
          <ConnectPage status={status} />
        )}
        {live &&
          page &&
          !BESIDE_PLOTS.has(page) &&
          played &&
          playback?.state === "opening" && (
            <Waiting title={recordingTitleOf(played)} verb="Opening" />
          )}

        {live && route === "live" && bridgeOpen && bridgeStatus && (
          <LivePage
            // A fresh page per source.
            key={`${bridgeStatus.kind}:${bridgeKey}`}
            link={live.link}
            status={bridgeStatus}
            mac={mac}
            onError={fail}
            onDisconnect={() => {
              void bridge.disconnect();
              go("machines");
            }}
            onConnect={(address, kind) => {
              bridge
                .connect(address, kind)
                .catch((error: unknown) =>
                  fail(error instanceof Error ? error.message : String(error)),
                );
            }}
            onPlayback={bridge.refresh}
            onShown={setLiveShown}
            commandsRef={liveCommands}
            paletteSlot={setPaletteSlot}
            assistantSlot={setAssistantSlot}
          />
        )}
        {live && route === "live" && !bridgeOpen && bridgeStatus && (
          <Page
            title="Live"
            description="No source is open. Connect to a ROS bridge or open a recording on the home screen."
          >
            {null}
          </Page>
        )}

        {live && route === "machines" && (
          <MachinesPage
            ref={home}
            status={status}
            recent={machine.recent}
            onConnect={machine.connect}
            onRun={machine.run}
            onAsked={() => setWantOpen(true)}
            onOpen={() => go("timeline")}
            onOpenDemo={() => void openDemo()}
            onDisconnect={machine.disconnect}
            onForget={machine.forgetMachine}
            made={made}
            onProbe={probe}
            asked={asked?.to ?? null}
            onAskedTaken={() => setAsked(null)}
            newAsked={newAsked}
            onNewTaken={() => setNewAsked(false)}
            bridges={bridge}
            onOpenBridge={() => go("live")}
            mac={mac}
          />
        )}
        {live && route === "agents" && (
          <AgentsPage
            status={agents.status}
            onRule={agents.setRule}
            onAllowAgents={agents.allowAgents}
            sourceOpen={bridgeOpen}
            onUsageLimits={usageLimits}
            onOpenAssistant={() => {
              if (!assistantShown) toggleAssistant("slide");
              else setAssistantFocus((n) => n + 1);
            }}
            mac={mac}
          />
        )}
        {live &&
          route === "recordings" &&
          (recordings.status?.folder ? (
            <RecordingsPage
              status={recordings.status}
              controls={recordings}
              onPlay={(file, from) => {
                setPlayed(file, from);
                go("timeline");
              }}
              find={sought}
              onFind={setSought}
              liveSignals={
                recordings.status.auto
                  ? signalsFrom(machine.signals, recordings.status.auto.machine)
                  : []
              }
            />
          ) : (
            <Page
              title="Recordings"
              description="This engine was started with recording turned off."
            >
              {null}
            </Page>
          ))}

        {shellAlive && live && status && (
          <ShellDrawer
            // A fresh shell for each machine. Logs beside it is keyed by the
            // machine too, so this key says what it is.
            key={`shell:${status.address ?? ""}`}
            link={live.link}
            status={status}
            shown={shellShown && shellOffered}
            focusAsk={shellFocus}
            onHide={toggleShell}
            onRunning={setShellRunning}
            addProblem={addShellProblem(machineFiles(status))}
            mac={mac}
          />
        )}

        {agents.status && (agents.status.asking.length > 0 || heldShown) && (
          <AgentRequests
            asking={agents.status.asking}
            onDecide={agents.decide}
            heldSinceNs={heldShown ? agents.status.heldSinceNs : null}
            onAllowAgents={agents.allowAgents}
            link={live?.link ?? null}
            onShowPlan={
              framed && viamPages && !played && page !== "scene"
                ? () => go("scene")
                : undefined
            }
          />
        )}
      </main>
      {live && (
        <SidePanel
          name="assistant"
          open={assistantShown}
          motion={assistantMotion}
          side="right"
          width="w-95"
          // Every page's bar is h-11, the live page's with Stop in it, inside the
          // inset's 8 px margin; the bar keeps the room its controls need.
          floatBelow="top-13"
          leastMain={LEAST_BESIDE_BAR_PX}
          reveal="column"
        >
          <AssistantPanel
            link={live.link}
            shown={assistantShown}
            focusAsk={assistantFocus}
            onHide={() => toggleAssistant("instant")}
            mac={mac}
            asking={agents.status?.asking ?? NO_CALLS}
            onDecide={(call, allow) => void agents.decide(call, allow)}
          />
        </SidePanel>
      )}
      <LaunchScreen engine={engine} />
    </div>
  );
}

/**
 * The arrangement of plots for the signals of `source`, kept in local storage per
 * source. Read when a source is first shown; until it has signals, a source with
 * nothing saved has no arrangement.
 */
function useLayout(
  source: string,
  signals: SignalInfo[] | null,
): [Layout | null, (change: (layout: Layout) => Layout) => void] {
  const [shown, setShown] = useState<{ source: string; layout: Layout } | null>(
    null,
  );

  useEffect(() => {
    if (!signals) return;
    setShown((current) => {
      if (current?.source === source) return current;
      const layout =
        parseLayout(localStorage.getItem(layoutKeyFor(source))) ??
        (signals.length > 0
          ? defaultLayout(signals.map((signal) => signal.name))
          : null);
      return layout ? { source, layout } : null;
    });
  }, [source, signals]);

  useEffect(() => {
    if (shown) {
      localStorage.setItem(
        layoutKeyFor(shown.source),
        serializeLayout(shown.layout),
      );
    }
  }, [shown]);

  const change = useCallback(
    (edit: (layout: Layout) => Layout) =>
      setShown((current) =>
        current ? { ...current, layout: edit(current.layout) } : current,
      ),
    [],
  );
  return [shown?.source === source ? shown.layout : null, change];
}

/**
 * Shown in place of the plots while a machine has given nothing to plot yet, or a
 * recording is being opened.
 */
function Waiting({
  title,
  verb = "Waiting for numbers from",
}: {
  title: string;
  verb?: string;
}) {
  return (
    <div className="grid flex-1 place-items-center">
      <div data-testid="waiting" className="flex flex-col items-center gap-4">
        <BrandMark className="h-10" working />
        <p className="text-[13px] text-zinc-500">
          {verb} <span className="text-zinc-900">{title}</span>…
        </p>
      </div>
    </div>
  );
}
