"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { TracePanel } from "@/components/trace-panel/trace-panel";
import type { RecordingFile, SignalInfo } from "@/lib/datalink/client";
import {
  type PaletteItem,
  type PaletteState,
  runCommand,
} from "@/lib/workbench/command-palette";
import { controllableOf } from "@/lib/workbench/controls";
import {
  defaultLayout,
  type Layout,
  parseLayout,
  serializeLayout,
  toggleSignal,
} from "@/lib/workbench/layout";
import {
  canMove,
  DEMO_SOURCE,
  describeMachine,
  layoutKeyFor,
  signalsFrom,
  viewedSource,
} from "@/lib/workbench/machine";
import { recordingTitle as recordingTitleOf } from "@/lib/workbench/recordings";
import {
  isToggleListKey,
  parseListShown,
  serializeListShown,
} from "@/lib/workbench/signal-list-toggle";
import { useAgents } from "@/lib/workbench/use-agents";
import { useEngine } from "@/lib/workbench/use-engine";
import { useMachine } from "@/lib/workbench/use-machine";
import { usePlayback, useRecordings } from "@/lib/workbench/use-recordings";
import { GamingControllerIcon, SquareListIcon } from "../icons/bulk.generated";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { ICON_BUTTON } from "../ui/styles";
import { AgentMenu } from "./agent-menu";
import { AgentRequests } from "./agent-requests";
import { CommandPalette } from "./command-palette";
import { ConfigPanel } from "./config-panel";
import { CONTROL_PANEL_ID, ControlPanel } from "./control-panel";
import { MachineMenu, type MachineMenuHandle } from "./machine-menu";
import { PlaybackBar } from "./playback-bar";
import { RecordingsMenu } from "./recordings-menu";
import { SIGNAL_LIST_ID, SignalList } from "./signal-list";
import { StopButton } from "./stop-button";

/** Where the choice to hide the signal list is kept between runs. */
const LIST_KEY = "disrupt.signal-list.v1";

/**
 * The whole window: the signal list, the plots, and the line at the top saying what
 * the app is connected to.
 */
export function Workbench() {
  const [engine, fail] = useEngine();
  const live = engine.status === "live" ? engine : null;
  const machine = useMachine(live?.link ?? null, live?.signals ?? null, fail);
  const agents = useAgents(live?.link ?? null, fail);
  const recordings = useRecordings(live?.link ?? null, fail);

  // A recording being played back takes the place of the live view; the machine
  // stays connected, and Stop still reaches it.
  const [played, setPlayedFile] = useState<RecordingFile | null>(null);
  const playback = usePlayback(played);
  // Why the recording stopped playing, such as its link closing.
  const [playProblem, setPlayProblem] = useState<string | null>(null);
  const setPlayed = useCallback((file: RecordingFile | null) => {
    setPlayProblem(null);
    setPlayedFile(file);
  }, []);
  const replay = playback?.state === "open" ? playback : null;

  // The machine asked for, once there is one; until then the demo. While playing
  // back, the machine recorded, so its plots are arranged as they are live.
  const source = played
    ? (played.machine ?? DEMO_SOURCE)
    : viewedSource(machine.status);
  const signals = useMemo(() => {
    if (played) return replay ? replay.catalog.signals : null;
    return live ? signalsFrom(machine.signals, source) : null;
  }, [played, replay, live, machine.signals, source]);
  const shownLink = played ? (replay?.link ?? null) : (live?.link ?? null);
  const [layout, changeLayout] = useLayout(source, signals);

  const [mac, setMac] = useState(true);
  useEffect(() => {
    setMac(/Mac|iPhone|iPad/.test(navigator.userAgent));
  }, []);

  // Hiding the signal list gives the plots the whole window.
  const [listShown, setListShown] = useState(true);
  // Nothing slides on the first paint, whatever was saved.
  const [listMotion, setListMotion] = useState<PanelMotion>("instant");
  const listToggle = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    setListShown(parseListShown(localStorage.getItem(LIST_KEY)));
  }, []);

  const toggleList = useCallback((motion: PanelMotion) => {
    setListMotion(motion);
    setListShown((shown) => {
      localStorage.setItem(LIST_KEY, serializeListShown(!shown));
      return !shown;
    });
    // Focus inside a list that is about to vanish would be lost; keep it nearby.
    if (document.activeElement?.closest(`#${SIGNAL_LIST_ID}`)) {
      listToggle.current?.focus();
    }
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isToggleListKey(event, mac)) return;
      event.preventDefault();
      toggleList("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, toggleList]);

  const listLabel = listShown ? "Hide signal list" : "Show signal list";

  // The control panel, for a machine with any component on it: each takes at least a
  // DoCommand.
  const status = machine.status;
  const drivable =
    !played &&
    status?.state === "connected" &&
    controllableOf(status.resources).length > 0;
  const [controlShown, setControlShown] = useState(false);
  const [controlMotion, setControlMotion] = useState<PanelMotion>("instant");
  const [controlled, setControlled] = useState<string | null>(null);
  const controlToggle = useRef<HTMLButtonElement>(null);
  const toggleControl = (motion: PanelMotion) => {
    setControlMotion(motion);
    setControlShown((shown) => !shown);
    if (document.activeElement?.closest(`#${CONTROL_PANEL_ID}`)) {
      controlToggle.current?.focus();
    }
  };
  const control = (name: string, motion: PanelMotion = "slide") => {
    setControlled(name);
    setControlMotion(motion);
    setControlShown(true);
  };
  // Counts presses of Stop, so the panel stops calling an ended move running.
  const [stops, setStops] = useState(0);
  const stopAll = useCallback(() => {
    setStops((n) => n + 1);
    return machine.stop();
  }, [machine.stop]);
  const controlLabel = controlShown ? "Hide controls" : "Show controls";

  // The configuration of a machine this app ran, opened from the machine popover.
  const ran = played ? null : (status?.run ?? null);
  const [configShown, setConfigShown] = useState(false);

  // The command palette reaches what the header and its popovers offer.
  const machineMenu = useRef<MachineMenuHandle>(null);
  const agentMenu = useRef<{ open: () => void }>(null);
  const recordingsMenu = useRef<{ open: () => void }>(null);
  const recordingsKept = recordings.status?.folder != null;
  const stopButton = useRef<{ stop: () => void }>(null);
  const paletteState = useMemo<PaletteState>(
    () => ({
      status,
      recent: machine.recent,
      signals: signals ?? [],
      layout,
      listShown,
      controlShown,
      drivable,
      recordings: recordingsKept,
      playing: played !== null,
      mac,
    }),
    [
      status,
      machine.recent,
      signals,
      layout,
      listShown,
      controlShown,
      drivable,
      recordingsKept,
      played,
      mac,
    ],
  );
  // Chosen from the keyboard as often as not, so no panel slides.
  const runItem = (item: PaletteItem) =>
    runCommand(item.command, {
      control: (name) => control(name, "instant"),
      changeLayout,
      connect: (to) => machineMenu.current?.connect(to),
      openMachine: (switching) => machineMenu.current?.open(switching),
      disconnect: () => void machine.disconnect(),
      editConfig: () => setConfigShown(true),
      openAgents: () => agentMenu.current?.open(),
      openRecordings: () => recordingsMenu.current?.open(),
      backToLive: () => setPlayed(null),
      toggleList: () => toggleList("instant"),
      toggleControls: () => toggleControl("instant"),
      stop: () => stopButton.current?.stop(),
      newId: () => crypto.randomUUID(),
    });

  return (
    <main className="relative flex h-dvh flex-col bg-white tracking-tight text-zinc-900">
      {/* The window already says "Disrupt". This line says what it is connected to. */}
      <header className="flex h-11 shrink-0 items-center gap-2 px-4">
        <h1 className="sr-only">Disrupt</h1>
        {live && layout && (
          <button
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
        {live && played ? (
          <PlaybackBar
            file={played}
            problem={
              playback?.state === "failed" ? playback.problem : playProblem
            }
            onBack={() => setPlayed(null)}
          />
        ) : live ? (
          <MachineMenu
            ref={machineMenu}
            status={machine.status}
            recent={machine.recent}
            onConnect={machine.connect}
            onRun={machine.run}
            onDisconnect={machine.disconnect}
            onEditConfig={() => setConfigShown(true)}
            onForget={machine.forgetMachine}
            onControl={drivable ? control : undefined}
          />
        ) : (
          <p
            data-testid="status"
            data-status={engine.status}
            className="flex items-center gap-2 text-[13px] font-medium tracking-tighter text-zinc-900"
          >
            <span
              aria-hidden
              className={
                engine.status === "error"
                  ? "size-1.5 rounded-full bg-red-500"
                  : "size-1.5 rounded-full bg-zinc-300"
              }
            />
            {engine.status === "connecting" && "Connecting…"}
            {engine.status === "error" &&
              `Engine unavailable: ${engine.message}`}
          </p>
        )}
        {live && !played && recordings.status?.folder && (
          <RecordingsMenu
            ref={recordingsMenu}
            status={recordings.status}
            controls={recordings}
            onPlay={setPlayed}
          />
        )}
        <div className="ml-auto flex shrink-0 items-center gap-3">
          {live && <CommandPalette state={paletteState} onRun={runItem} />}
          {live && (
            <AgentMenu
              ref={agentMenu}
              status={agents.status}
              onRule={agents.setRule}
            />
          )}
          {drivable && (
            <button
              ref={controlToggle}
              type="button"
              aria-label={controlLabel}
              aria-expanded={controlShown}
              aria-controls={CONTROL_PANEL_ID}
              title={controlLabel}
              onClick={(event) =>
                toggleControl(event.detail === 0 ? "instant" : "slide")
              }
              className={ICON_BUTTON}
            >
              <GamingControllerIcon className="size-4" />
            </button>
          )}
          {status?.state === "connected" && canMove(status.resources) && (
            <StopButton ref={stopButton} onStop={stopAll} mac={mac} />
          )}
        </div>
      </header>

      {live && shownLink && signals && layout && (
        <div className="flex min-h-0 flex-1">
          <SidePanel
            name="signals"
            open={listShown}
            motion={listMotion}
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
              means nothing on another. */}
          <TracePanel
            key={played ? `played:${played.file}` : source}
            link={shownLink}
            signals={signals}
            layout={layout}
            onLayout={changeLayout}
            onError={played ? setPlayProblem : fail}
            log={played !== null || ran !== null}
            playback={played !== null}
          />
          <SidePanel
            name="config"
            open={configShown && ran !== null}
            motion="slide"
            side="right"
            width="w-96"
          >
            {ran && (
              <ConfigPanel
                link={live.link}
                open={configShown}
                mac={mac}
                onClose={() => setConfigShown(false)}
              />
            )}
          </SidePanel>
          <SidePanel
            name="control"
            open={controlShown && drivable}
            motion={controlMotion}
            side="right"
            width="w-80"
          >
            {status && drivable && (
              <ControlPanel
                link={live.link}
                status={status}
                signals={signals}
                selected={controlled}
                onSelect={setControlled}
                stops={stops}
              />
            )}
          </SidePanel>
        </div>
      )}
      {live && played && playback?.state === "opening" && (
        <Waiting title={recordingTitleOf(played)} verb="Opening" />
      )}
      {live && !played && source !== DEMO_SOURCE && !layout && (
        <Waiting title={describeMachine(machine.status).title} />
      )}
      {agents.status && agents.status.asking.length > 0 && (
        <AgentRequests asking={agents.status.asking} onDecide={agents.decide} />
      )}
    </main>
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
      <p className="text-[13px] text-zinc-500">
        {verb} <span className="text-zinc-900">{title}</span>…
      </p>
    </div>
  );
}
