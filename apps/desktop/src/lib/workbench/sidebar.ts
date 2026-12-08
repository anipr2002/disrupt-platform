/**
 * What the sidebar lists, and which machine is open. Kept free of React so the rules
 * can be tested; the component only draws them.
 *
 * A place appears once there is something behind it: Control once the open machine
 * has a component to drive, Tuning once it has a motor whose loop this app can reach,
 * Logs and Configure once it is a machine this app runs from a file, Scene once it has
 * parts with frames, Connect for a real machine rather than the demo or a
 * recording, and Dashboards for a machine with an address to keep them by, live or
 * played back.
 */

import type { MachineStatus } from "@/lib/datalink/client";
import { describeMachine } from "./machine";
import {
  isMachinePage,
  isViamPage,
  MACHINE_PAGES,
  type MachinePage,
  ROUTE_TITLES,
  type Route,
} from "./route";

/** The machine whose pages are shown, and what it is. */
export interface OpenMachine {
  /**
   * `machine`: one the engine is connected to, or trying to reach.
   * `demo`: the made-up signals, opened from the home screen.
   * `recording`: a recording being played back in place of the live view.
   */
  kind: "machine" | "demo" | "recording";
  title: string;
}

/**
 * The open machine. A recording being played back comes first; then a machine the
 * engine is connected to, wherever the person is in the app. The demo is open only
 * while one of its pages is shown, so going home with no machine leaves nothing open.
 */
export function openMachine({
  status,
  route,
  recording,
  name = null,
}: {
  status: MachineStatus | null;
  route: Route;
  /** The title of the recording being played back, if one is. */
  recording: string | null;
  /** What the machine connected to is called, when this app made it. */
  name?: string | null;
}): OpenMachine | null {
  if (recording !== null) return { kind: "recording", title: recording };
  if (status && status.state !== "idle") {
    return { kind: "machine", title: name ?? describeMachine(status).title };
  }
  if (isMachinePage(route)) {
    return { kind: "demo", title: describeMachine(null).title };
  }
  return null;
}

/** What the open machine offers beyond its timeline. */
export interface MachineAbilities {
  /** Connected, with a component to drive. */
  drivable: boolean;
  /**
   * Connected, run by this app from a configuration file, with a motor: its loop's
   * gains live in that file.
   */
  tunable: boolean;
  /** It has a log: run by this app, or a recording of one played back. */
  logged: boolean;
  /** Run by this app from a configuration file, so the file can be edited. */
  configurable: boolean;
  /** A real machine, with an address to reach it at from elsewhere. */
  reachable: boolean;
  /**
   * Its configuration gives parts frames, so it has a scene to show: a machine whose
   * frame system has been read, or a recording that kept one. A scene of the world's
   * grid alone would be an empty page.
   */
  framed?: boolean;
  /**
   * A real machine, or a recording of one: dashboards are kept by the machine's
   * address, so the demo has none.
   */
  dashboards?: boolean;
  /**
   * Whether the pages only a Viam machine has are shown at all (`viamPagesShown`).
   * Off, they are offered whatever the machine has behind them.
   */
  viamPages?: boolean;
}

/** An open machine with nothing beyond its timeline, such as the demo. */
export const ONLY_TIMELINE: MachineAbilities = {
  drivable: false,
  tunable: false,
  logged: false,
  configurable: false,
  reachable: false,
};

/** The machine's pages that have something behind them, in the sidebar's order. */
export function machinePages(abilities: MachineAbilities): MachinePage[] {
  const offered: Record<MachinePage, boolean> = {
    timeline: true,
    dashboards: abilities.dashboards ?? false,
    control: abilities.drivable,
    tuning: abilities.tunable,
    scene: abilities.framed ?? false,
    logs: abilities.logged,
    configure: abilities.configurable,
    connect: abilities.reachable,
  };
  return MACHINE_PAGES.filter(
    (page) => offered[page] && (abilities.viamPages || !isViamPage(page)),
  );
}

/**
 * The page drawn for `route`. A page the machine cannot offer right now, such as
 * Control while it reconnects or any page hidden by `viamPages`, falls back to the
 * timeline; the address keeps the page asked for, so it comes back when the machine
 * does.
 */
export function shownPage(
  route: MachinePage,
  abilities: MachineAbilities,
): MachinePage {
  return machinePages(abilities).includes(route) ? route : "timeline";
}

export interface SidebarEntry {
  route: Route;
  title: string;
}

export interface SidebarSection {
  /** The open machine's name over its pages; none over the app's areas. */
  title: string | null;
  entries: SidebarEntry[];
}

const entry = (route: Route): SidebarEntry => ({
  route,
  title: ROUTE_TITLES[route],
});

/**
 * The sidebar: the home screen, the open machine's pages under its name, the open ROS
 * bridge's under its address, then the app's areas. Recordings are listed only where
 * the engine keeps them.
 */
export function sidebarSections({
  open,
  abilities,
  recordings,
  bridge = null,
}: {
  open: OpenMachine | null;
  abilities: MachineAbilities;
  recordings: boolean;
  /** The ROS bridge connected or being reached, by its address as listed. */
  bridge?: string | null;
}): SidebarSection[] {
  const sections: SidebarSection[] = [
    { title: null, entries: [entry("machines")] },
  ];
  if (open) {
    sections.push({
      title: open.title,
      entries: machinePages(abilities).map(entry),
    });
  }
  if (bridge) {
    sections.push({ title: bridge, entries: [entry("live")] });
  }
  sections.push({
    title: null,
    entries: [entry("agents"), ...(recordings ? [entry("recordings")] : [])],
  });
  return sections;
}
