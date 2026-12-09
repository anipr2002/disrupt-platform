/**
 * The command palette: everything the app can reach by typing. Which items there are
 * for the app's state, how typing narrows and orders them, and what each one does.
 * Kept free of React so the rules can be tested; the component only draws them.
 */

import type { MachineStatus, SignalInfo } from "@/lib/datalink/client";
import type { SourceKind } from "@/lib/live/bridge";
import { controllableOf } from "./controls";
import { addPlot, type Layout, toggleSignal } from "./layout";
import { kindOf, stopOffered } from "./machine";
import { MAX_SIGNALS_PER_PLOT } from "./palette";
import { type RecentMachine, recentId } from "./recent-machines";
import { ROUTE_TITLES, type Route } from "./route";
import { searchSignals } from "./search";
import type { SidebarSize } from "./sidebar-size";
import type { KeyPress } from "./signal-list-toggle";

/** What running an item does. */
export type Command =
  | { kind: "control"; component: string }
  | { kind: "plot"; signal: string }
  /** Connects to a machine used before, or runs it again from its configuration. */
  | { kind: "connect"; to: string }
  /** Goes to the home screen, at the place to type an address. */
  | { kind: "open-machine" }
  | { kind: "new-machine" }
  | { kind: "disconnect" }
  | { kind: "run-again"; config: string }
  /** Goes to a place in the sidebar. */
  | { kind: "go"; route: Route }
  | { kind: "toggle-list" }
  | { kind: "toggle-shell" }
  | { kind: "toggle-assistant" }
  | { kind: "toggle-sidebar" }
  | { kind: "add-plot" }
  | { kind: "back-to-live" }
  /** Begins an episode now, or ends the one begun. */
  | { kind: "begin-episode" }
  | { kind: "end-episode" }
  | { kind: "stop" }
  /** Something done on the dashboard shown. */
  | { kind: "dashboard"; does: DashboardCommand }
  /** Goes to the home screen, to connect to a ROS bridge or open a recording. */
  | { kind: "open-source"; what: "bridge" | "recording" | "server" }
  /** Opens a source opened before: an address, or files one per line. */
  | { kind: "source"; source: SourceKind; url: string }
  /** Something done on the live page. */
  | { kind: "live"; does: LiveCommand }
  /** Shows every keyboard shortcut. */
  | { kind: "shortcuts" }
  /** Installs the downloaded release of the app and restarts into it. */
  | { kind: "update" };

/** What the palette does on the live page of a ROS source or recording. */
export type LiveCommand =
  | { kind: "show-topic"; topic: string }
  | { kind: "add-panel" }
  | { kind: "toggle-topics" }
  | { kind: "toggle-problems" }
  | { kind: "play-pause" }
  | { kind: "export-range" }
  | { kind: "export-video" }
  | { kind: "ask-range" }
  | { kind: "stop" }
  | { kind: "close" };

/** What the palette knows of the ROS source or recording open. */
export interface LiveShown {
  /** Its name as the live page titles it. */
  title: string;
  files: boolean;
  /** Whether it answers now; a source not reached offers only closing it. */
  connected: boolean;
  /** Whether this app can publish on it, and so has something to stop. */
  canStop: boolean;
  /** Its readable topics, by name, with their schemas. */
  topics: readonly { topic: string; schema: string }[];
  /** Null off the live page. */
  topicsShown: boolean | null;
  problemsShown: boolean | null;
  /** For a recording: whether it plays. */
  playing: boolean | null;
  /** Whether a range is chosen on it, to export (a recording's) or ask about. */
  hasRange?: boolean;
}

/** A source opened before, for the palette. */
export interface RecentSource {
  kind: SourceKind;
  url: string;
  title: string;
  detail: string | null;
}

/** What the palette does on the Dashboards page. */
export type DashboardCommand =
  | { kind: "add-panel" }
  | { kind: "new" }
  | { kind: "show"; id: string }
  | { kind: "maximise" }
  | { kind: "close-panel" };

/** What the palette knows of the Dashboards page while it is shown. */
export interface DashboardsShown {
  /** Every dashboard of the machine, in order. */
  dashboards: readonly { id: string; name: string }[];
  shown: string | null;
  /** The title of the panel the keyboard is in, if any. */
  focused: string | null;
  /** Whether that panel fills the page. */
  maximised: boolean;
}

/** The kinds of item, in the order they are listed before anything is typed. */
export type Group =
  | "actions"
  | "places"
  | "components"
  | "machines"
  | "sources"
  | "topics"
  | "signals";

export const GROUP_TITLES: Record<Group, string> = {
  actions: "Actions",
  places: "Go to",
  components: "Components",
  machines: "Recent machines",
  sources: "Recent sources",
  topics: "Topics",
  signals: "Signals",
};

/** Words that find a place by what is done there, not only by its name. */
const PLACE_KEYWORDS: Record<Route, string> = {
  machines: "home connect add switch address",
  timeline: "plots signals traces log",
  dashboards: "dashboard workspace panels tiles layout teleop operator",

  control: "controls drive move components",
  tuning: "pid gains control loop step auto-tune motor",
  scene: "3d frames poses arm obstacles geometry kinematics",
  logs: "log errors warnings viam-server output search",
  configure: "edit configuration config json",
  connect: "address api key code sdk python go typescript",
  agents: "agent access rules allow ask refuse mcp",
  recordings: "record replay playback keep mcap",
  live: "ros bridge topics raw messages plot foxglove problems",
};

export interface PaletteItem {
  /** Unique among the items. */
  id: string;
  group: Group;
  /** What happens, as a verb: "Control", "Plot", "Add a plot". */
  verb: string;
  /** What it happens to, when anything: a component's or a signal's name. */
  subject: string | null;
  /** A quiet word or two at the end of the row: a component's kind, a unit. */
  detail: string | null;
  /** The item's own shortcut, as it reads on this computer: "⌘B". */
  shortcut: string | null;
  /** Words that find the item without being shown. */
  keywords: string | null;
  command: Command;
}

/** What the palette needs to know about the app to offer the right items. */
export interface PaletteState {
  status: MachineStatus | null;
  recent: readonly RecentMachine[];
  /** The signals of the plots on screen; none on a page without plots. */
  signals: readonly SignalInfo[];
  /** The plots on screen; null on a page without them. */
  layout: Layout | null;
  /** Where the person is, as the sidebar marks it. */
  here: Route;
  /** Every place the sidebar lists, in its order. */
  places: readonly Route[];
  listShown: boolean;
  /** How the sidebar is shown now: with names, or collapsed to its icons. */
  sidebar?: SidebarSize;
  /** Whether there is something to control: connected, with a component. */
  drivable: boolean;
  /**
   * Whether a recording is being played back. The machine is then out of reach of
   * the palette, except for Stop.
   */
  playing: boolean;
  /**
   * The name of the episode begun and not yet ended; `null` when none is; `undefined`
   * when none can be begun, as with no machine being recorded or while playing back.
   */
  episode?: string | null;
  /** Whether this app keeps a folder of machines it makes, and so can make one. */
  canMake: boolean;
  /**
   * Whether a viam-server can be connected to from the home screen: only while Viam's
   * pages are shown (`viamPagesShown`). Unless false, it can.
   */
  viam?: boolean;
  /**
   * Whether the shell on the machine is shown, or null where none can be: no
   * machine open, or a recording being played back.
   */
  shell: "shown" | "hidden" | null;
  /**
   * Whether the built-in assistant is shown, or null where it cannot be: with no
   * engine to start it.
   */
  assistant?: "shown" | "hidden" | null;
  /** The Dashboards page, while it is shown. */
  dashboards?: DashboardsShown | null;
  /** The ROS source or recording open, if any. */
  live?: LiveShown | null;
  /** ROS sources and recordings opened before, newest first. */
  sources?: readonly RecentSource[];
  /**
   * The release of the app downloaded and installable now; null when there is none, or
   * while restarting must wait (`restartHeld`).
   */
  update?: string | null;
  mac: boolean;
}

/** The most items listed once something is typed: the rest are a few letters away. */
export const MOST_SHOWN = 50;

/**
 * Whether a key press opens or closes the palette: ⌘K on a Mac and Ctrl+K elsewhere,
 * as in most editors and launchers. Ctrl+K on a Mac is left to text fields, which use
 * it to delete to the end of the line.
 */
export function isPaletteKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "k") return false;
  if (press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

/** How a shortcut with the platform's command key reads: "⌘B" or "Ctrl+B". */
export function shortcutWords(key: string, mac: boolean): string {
  return mac ? `⌘${key}` : `Ctrl+${key}`;
}

const action = (
  id: string,
  verb: string,
  command: Command,
  more: Partial<PaletteItem> = {},
): PaletteItem => ({
  id: `action:${id}`,
  group: "actions",
  verb,
  subject: null,
  detail: null,
  shortcut: null,
  keywords: null,
  command,
  ...more,
});

/** What can be done on the live page, while it is shown. */
function liveActions(state: PaletteState): PaletteItem[] {
  const live = state.live;
  if (!live || live.topicsShown === null) return [];
  const does = (d: LiveCommand): Command => ({ kind: "live", does: d });
  const { mac } = state;
  const items: PaletteItem[] = [];
  if (live.connected)
    items.push(
      action("live-add-panel", "Add panel", does({ kind: "add-panel" }), {
        keywords:
          "dashboard plot image 3d map log raw messages gauge teleop panel",
      }),
    );
  if (live.playing !== null)
    items.push(
      action(
        "live-play",
        live.playing ? "Pause" : "Play",
        does({ kind: "play-pause" }),
        { shortcut: "Space", keywords: "playback recording" },
      ),
    );
  if (live.files && live.hasRange)
    items.push(
      action(
        "live-export-range",
        "Export the range",
        does({ kind: "export-range" }),
        {
          shortcut: mac ? "⇧⌘E" : "Ctrl+Shift+E",
          keywords: "trim save copy mcap file download topics",
        },
      ),
      action(
        "live-export-video",
        "Export the range as a video",
        does({ kind: "export-video" }),
        { keywords: "mp4 gif movie record screen dashboard clip share" },
      ),
    );
  if (live.connected && live.hasRange)
    items.push(
      action(
        "live-ask-range",
        "Ask the assistant about the range",
        does({ kind: "ask-range" }),
        { keywords: "slice question claude codex agent explain why" },
      ),
    );
  items.push(
    action(
      "live-topics",
      live.topicsShown ? "Hide topics" : "Show topics",
      does({ kind: "toggle-topics" }),
      { shortcut: shortcutWords("B", mac), keywords: "list sidebar" },
    ),
    action(
      "live-problems",
      live.problemsShown ? "Hide problems" : "Show problems",
      does({ kind: "toggle-problems" }),
      { keywords: "errors warnings issues" },
    ),
  );
  if (live.canStop)
    items.push(
      action(
        "live-stop",
        "Stop everything this app publishes",
        does({ kind: "stop" }),
        { shortcut: shortcutWords(".", mac), keywords: "halt teleop zero" },
      ),
    );
  items.push(
    action(
      "live-close",
      live.files ? "Close recording" : "Disconnect",
      does({ kind: "close" }),
      { subject: live.title, keywords: "close disconnect source" },
    ),
  );
  return items;
}

/** Every item the palette offers for `state`, grouped and in the order listed. */
export function paletteItems(state: PaletteState): PaletteItem[] {
  const { status, layout, mac } = state;
  const machineState = status?.state ?? "idle";
  const idle = machineState === "idle";
  const run = status?.run ?? null;
  const items: PaletteItem[] = [];

  if (layout)
    items.push(action("add-plot", "Add a plot", { kind: "add-plot" }));
  items.push(...liveActions(state));
  const board = state.dashboards;
  if (board) {
    const does = (d: DashboardCommand): Command => ({
      kind: "dashboard",
      does: d,
    });
    items.push(
      action("dashboard-add-panel", "Add panel", does({ kind: "add-panel" }), {
        keywords: "dashboard scene plot camera control log readings tile split",
      }),
    );
    if (board.focused) {
      items.push(
        action(
          "dashboard-maximise",
          board.maximised ? "Restore panel" : "Maximise panel",
          does({ kind: "maximise" }),
          {
            subject: board.focused,
            shortcut: mac ? "⇧⌘↩" : "Ctrl+Shift+Enter",
            keywords: "zoom fill full screen dashboard",
          },
        ),
        action(
          "dashboard-close-panel",
          "Close panel",
          does({ kind: "close-panel" }),
          {
            subject: board.focused,
            keywords: "remove dashboard",
          },
        ),
      );
    }
    items.push(
      action("dashboard-new", "New dashboard", does({ kind: "new" }), {
        keywords: "make create workspace",
      }),
    );
    for (const dashboard of board.dashboards) {
      if (dashboard.id === board.shown) continue;
      items.push(
        action(
          `dashboard-show:${dashboard.id}`,
          "Show dashboard",
          does({ kind: "show", id: dashboard.id }),
          { subject: dashboard.name, keywords: "switch dashboards" },
        ),
      );
    }
  }
  if (state.here === "timeline") {
    items.push(
      action(
        "toggle-list",
        state.listShown ? "Hide signal list" : "Show signal list",
        { kind: "toggle-list" },
        { shortcut: shortcutWords("B", mac) },
      ),
    );
  }
  if (state.shell) {
    items.push(
      action(
        "toggle-shell",
        state.shell === "shown" ? "Hide shell" : "Show shell",
        { kind: "toggle-shell" },
        {
          // The same key on every platform, as in most editors' terminals.
          shortcut: mac ? "⌃`" : "Ctrl+`",
          keywords: "terminal console command line ssh",
        },
      ),
    );
  }
  if (state.assistant) {
    items.push(
      action(
        "toggle-assistant",
        state.assistant === "shown" ? "Hide assistant" : "Show assistant",
        { kind: "toggle-assistant" },
        {
          shortcut: shortcutWords("I", mac),
          keywords: "ai agent chat ask claude code codex",
        },
      ),
    );
  }
  if (state.playing) {
    items.push(
      action(
        "back-to-live",
        "Back to live",
        { kind: "back-to-live" },
        { keywords: "recording playback stop playing" },
      ),
    );
  }
  if (state.episode !== undefined && !state.playing) {
    items.push(
      state.episode === null
        ? action(
            "begin-episode",
            "Begin episode",
            { kind: "begin-episode" },
            { keywords: "mark start trial attempt run recording" },
          )
        : action(
            "end-episode",
            "End episode",
            { kind: "end-episode" },
            { subject: state.episode, keywords: "mark finish stop trial" },
          ),
    );
  }
  if (run && !state.playing) {
    if (!run.running) {
      items.push(
        action(
          "run-again",
          "Run again",
          { kind: "run-again", config: run.config },
          { subject: run.config, keywords: "viam-server restart" },
        ),
      );
    }
  }
  if (!state.playing && (!idle || state.viam !== false)) {
    items.push(
      idle
        ? action(
            "connect",
            "Connect to a viam-server",
            { kind: "open-machine" },
            { keywords: "address viam-server" },
          )
        : action(
            "switch",
            "Switch machine",
            { kind: "open-machine" },
            { keywords: "connect address" },
          ),
    );
  }
  if (!state.playing) {
    items.push(
      action(
        "open-bridge",
        "Connect to a bridge",
        { kind: "open-source", what: "bridge" },
        {
          keywords:
            "ros ros2 foxglove_bridge rosbridge websocket address source live",
        },
      ),
      action(
        "open-recording",
        "Open recording",
        { kind: "open-source", what: "recording" },
        { keywords: "file mcap bag db3 ulog playback source" },
      ),
      action(
        "open-from-server",
        "Open a recording from a server",
        { kind: "open-source", what: "server" },
        {
          keywords:
            "platform server data upload device recordings remote foxglove",
        },
      ),
    );
  }
  if (state.canMake && !state.playing) {
    items.push(
      action(
        "new-machine",
        "New machine",
        { kind: "new-machine" },
        { keywords: "make create add simulated fake robot" },
      ),
    );
  }
  if (!idle && !state.playing) {
    items.push(
      action(
        "disconnect",
        // Letting go of a machine this app started stops it.
        run ? "Shut down" : "Disconnect",
        { kind: "disconnect" },
        { subject: status?.address ?? null },
      ),
    );
  }
  if (stopOffered(status)) {
    items.push(
      action(
        "stop",
        "Stop everything that can move",
        { kind: "stop" },
        { shortcut: shortcutWords(".", mac) },
      ),
    );
  }
  if (state.update) {
    items.push(
      action(
        "update",
        `Restart to update to ${state.update}`,
        { kind: "update" },
        { keywords: "upgrade new version release install" },
      ),
    );
  }
  items.push(
    action(
      "toggle-sidebar",
      state.sidebar === "icons" ? "Expand sidebar" : "Collapse sidebar",
      { kind: "toggle-sidebar" },
      { shortcut: "[", keywords: "navigation places icons hide show" },
    ),
    action(
      "shortcuts",
      "Keyboard shortcuts",
      { kind: "shortcuts" },
      { shortcut: "?", keywords: "keys help hotkeys cheat sheet" },
    ),
  );

  for (const place of state.places) {
    if (place === state.here) continue;
    items.push({
      id: `place:${place}`,
      group: "places",
      verb: "Go to",
      subject: ROUTE_TITLES[place],
      detail: null,
      shortcut: null,
      keywords: PLACE_KEYWORDS[place],
      command: { kind: "go", route: place },
    });
  }

  if (state.drivable && status) {
    for (const component of controllableOf(status.resources)) {
      items.push({
        id: `component:${component.name}`,
        group: "components",
        verb: "Control",
        subject: component.name,
        detail: kindOf(component.api),
        shortcut: null,
        keywords: null,
        command: { kind: "control", component: component.name },
      });
    }
  }

  const current = run?.config ?? status?.address ?? null;
  for (const machine of state.playing ? [] : state.recent) {
    const id = recentId(machine);
    if (id === current) continue;
    items.push({
      id: `machine:${id}`,
      group: "machines",
      verb: machine.config ? "Run" : idle ? "Connect to" : "Switch to",
      subject: id,
      detail:
        machine.components.length > 0 ? machine.components.join(", ") : null,
      shortcut: null,
      keywords: null,
      command: { kind: "connect", to: id },
    });
  }

  const openUrl = state.live ? state.live.title : null;
  for (const source of state.sources ?? []) {
    if (source.title === openUrl) continue;
    items.push({
      id: `source:${source.kind}:${source.url}`,
      group: "sources",
      verb: source.kind === "files" ? "Open" : "Connect to",
      subject: source.title,
      detail: source.detail,
      shortcut: null,
      keywords: `${source.url} ${source.kind === "files" ? "recording file" : "bridge ros"}`,
      command: { kind: "source", source: source.kind, url: source.url },
    });
  }

  if (state.live?.topicsShown !== null && state.live?.topicsShown !== undefined)
    for (const { topic, schema } of state.live.topics) {
      items.push({
        id: `topic:${topic}`,
        group: "topics",
        verb: "Show",
        subject: topic,
        detail: schema || null,
        shortcut: null,
        keywords: "latest message raw",
        command: { kind: "live", does: { kind: "show-topic", topic } },
      });
    }

  if (layout) {
    const active = layout.plots.find((plot) => plot.id === layout.active);
    const shown = new Set(active?.signals.map((signal) => signal.name));
    const room =
      active !== undefined && active.signals.length < MAX_SIGNALS_PER_PLOT;
    for (const signal of state.signals) {
      const plotted = shown.has(signal.name);
      items.push({
        id: `signal:${signal.name}`,
        group: "signals",
        verb: plotted ? "Remove" : "Plot",
        subject: signal.name,
        detail: plotted || room ? signal.unit || null : "on a new plot",
        shortcut: null,
        keywords: null,
        command: { kind: "plot", signal: signal.name },
      });
    }
  }
  return items;
}

/**
 * The text typing is matched against. The name comes first: how early a match starts
 * counts towards its rank, so a verb in front would rank "Plot motor1/position" above
 * "Control motor1" only because "Plot" is shorter. The verb still matches.
 */
export function haystack(item: PaletteItem): string {
  return [item.subject, item.detail, item.verb, item.keywords]
    .filter((part) => part !== null && part !== "")
    .join(" ");
}

/** A run of items under one title; untitled once something is typed. */
export interface Section {
  group: Group | null;
  items: PaletteItem[];
}

const LISTED_UNTYPED: Group[] = [
  "actions",
  "places",
  "components",
  "machines",
  "sources",
];

/**
 * What the palette lists for `query`.
 *
 * With nothing typed: the actions, then the places to go, then the components, then
 * the machines used before, under their titles. Signals wait to be typed for; a machine can have
 * thousands. Once something is typed: one list of everything that matches, best
 * first, at most `MOST_SHOWN` long.
 */
export function arrange(
  items: readonly PaletteItem[],
  query: string,
): Section[] {
  if (query.trim() === "") {
    return LISTED_UNTYPED.map((group) => ({
      group,
      items: items.filter((item) => item.group === group),
    })).filter((section) => section.items.length > 0);
  }
  const found = searchSignals(items.map(haystack), query)
    .slice(0, MOST_SHOWN)
    .map((index) => items[index]);
  return found.length > 0 ? [{ group: null, items: found }] : [];
}

/**
 * The row highlighted after a key press, moving through `count` rows and wrapping at
 * either end; null for a key that does not move it.
 */
export function moveHighlight(
  at: number,
  count: number,
  key: string,
): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return (at + 1) % count;
    case "ArrowUp":
      return (at - 1 + count) % count;
    default:
      return null;
  }
}

/**
 * The layout with `name` plotted, or taken out of the plot being edited if it is
 * there already. A signal with no room in that plot, or no plot to go to, gets a new
 * plot with the id `newPlotId`.
 */
export function plotSignal(
  layout: Layout,
  name: string,
  newPlotId: string,
): Layout {
  const active = layout.plots.find((plot) => plot.id === layout.active);
  const fits =
    active !== undefined &&
    (active.signals.some((signal) => signal.name === name) ||
      active.signals.length < MAX_SIGNALS_PER_PLOT);
  return fits
    ? toggleSignal(layout, name, newPlotId)
    : toggleSignal(addPlot(layout, newPlotId), name, newPlotId);
}

/** What the app does for each command. The workbench provides them. */
export interface Handlers {
  control: (component: string) => void;
  changeLayout: (edit: (layout: Layout) => Layout) => void;
  /**
   * Connects to a machine used before, by its `recentId`, or runs one from its
   * configuration file, showing how that goes on the home screen.
   */
  connect: (to: string) => void;
  /** Goes to the home screen, with the keyboard in the address field. */
  openMachine: () => void;
  /** Goes to the home screen, to make a machine there. */
  newMachine: () => void;
  disconnect: () => void;
  go: (route: Route) => void;
  backToLive: () => void;
  beginEpisode: () => void;
  endEpisode: () => void;
  toggleList: () => void;
  toggleShell: () => void;
  /** Shows or hides the built-in assistant. */
  toggleAssistant?: () => void;
  /** Collapses the sidebar to its icons, or expands it. */
  toggleSidebar?: () => void;
  stop: () => void;
  /** A fresh id for a plot. */
  newId: () => string;
  /** Does something on the dashboard shown. */
  dashboard?: (does: DashboardCommand) => void;
  /** Goes to the home screen to open a ROS source or a recording. */
  openSource?: (what: "bridge" | "recording" | "server") => void;
  /** Opens a source opened before. */
  source?: (kind: SourceKind, url: string) => void;
  /** Does something on the live page. */
  live?: (does: LiveCommand) => void;
  /** Shows the keyboard shortcuts. */
  shortcuts?: () => void;
  /** Installs the downloaded release and restarts. */
  update?: () => void;
}

export function runCommand(command: Command, on: Handlers): void {
  switch (command.kind) {
    case "control":
      on.control(command.component);
      break;
    case "plot": {
      const id = on.newId();
      on.changeLayout((layout) => plotSignal(layout, command.signal, id));
      break;
    }
    case "connect":
      on.connect(command.to);
      break;
    case "open-machine":
      on.openMachine();
      break;
    case "new-machine":
      on.newMachine();
      break;
    case "disconnect":
      on.disconnect();
      break;
    case "run-again":
      on.connect(command.config);
      break;
    case "go":
      on.go(command.route);
      break;
    case "back-to-live":
      on.backToLive();
      break;
    case "begin-episode":
      on.beginEpisode();
      break;
    case "end-episode":
      on.endEpisode();
      break;
    case "toggle-list":
      on.toggleList();
      break;
    case "toggle-shell":
      on.toggleShell();
      break;
    case "toggle-assistant":
      on.toggleAssistant?.();
      break;
    case "toggle-sidebar":
      on.toggleSidebar?.();
      break;
    case "add-plot": {
      const id = on.newId();
      on.changeLayout((layout) => addPlot(layout, id));
      break;
    }
    case "stop":
      on.stop();
      break;
    case "dashboard":
      on.dashboard?.(command.does);
      break;
    case "open-source":
      on.openSource?.(command.what);
      break;
    case "source":
      on.source?.(command.source, command.url);
      break;
    case "live":
      on.live?.(command.does);
      break;
    case "shortcuts":
      on.shortcuts?.();
      break;
    case "update":
      on.update?.();
      break;
  }
}
