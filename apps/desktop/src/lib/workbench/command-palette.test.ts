import { describe, expect, it, vi } from "vitest";
import type { MachineStatus, SignalInfo } from "@/lib/datalink/client";
import {
  arrange,
  type Command,
  type Handlers,
  haystack,
  isPaletteKey,
  type LiveShown,
  MOST_SHOWN,
  moveHighlight,
  type PaletteItem,
  type PaletteState,
  paletteItems,
  plotSignal,
  runCommand,
} from "./command-palette";
import type { Layout } from "./layout";
import { MAX_SIGNALS_PER_PLOT } from "./palette";
import type { RecentMachine } from "./recent-machines";

const press = (
  change: Partial<{
    key: string;
    metaKey: boolean;
    ctrlKey: boolean;
    altKey: boolean;
    shiftKey: boolean;
  }>,
) => ({
  key: "k",
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...change,
});

const signal = (name: string, unit = ""): SignalInfo => ({
  id: 0,
  name,
  unit,
  source: "",
});

const connected = (change: Partial<MachineStatus> = {}): MachineStatus => ({
  state: "connected",
  address: "bench:8080",
  problem: null,
  session: true,
  keyId: null,
  keyProblem: null,
  resources: [
    {
      api: "rdk:component:motor",
      name: "left",
      plotted: true,
      problem: null,
    },
    {
      api: "rdk:component:movement_sensor",
      name: "imu",
      plotted: true,
      problem: null,
    },
    {
      api: "rdk:service:motion",
      name: "builtin",
      plotted: false,
      problem: null,
    },
  ],
  run: null,
  access: null,
  sampling: null,
  health: null,
  ...change,
});

const recent = (
  address: string,
  change: Partial<RecentMachine> = {},
): RecentMachine => ({
  address,
  keyId: null,
  components: [],
  seenAt: 0,
  config: null,
  ...change,
});

const layout = (active: string[], more: Layout["plots"] = []): Layout => ({
  plots: [
    {
      id: "p1",
      signals: active.map((name, slot) => ({ name, slot })),
      range: { mode: "auto" },
    },
    ...more,
  ],
  active: "p1",
});

const state = (change: Partial<PaletteState> = {}): PaletteState => ({
  status: null,
  recent: [],
  signals: [signal("synthetic/0"), signal("synthetic/1")],
  layout: layout(["synthetic/0"]),
  here: "timeline",
  places: ["machines", "timeline", "agents"],
  listShown: true,
  drivable: false,
  playing: false,
  canMake: true,
  shell: null,
  mac: true,
  ...change,
});

const labels = (items: readonly PaletteItem[]) =>
  items.map((item) =>
    item.subject ? `${item.verb} ${item.subject}` : item.verb,
  );

const find = (items: readonly PaletteItem[], label: string) => {
  const item = items.find((i) => labels([i])[0] === label);
  if (!item) throw new Error(`no item "${label}" in ${labels(items)}`);
  return item;
};

describe("isPaletteKey", () => {
  it("accepts Command-K on a Mac", () => {
    expect(isPaletteKey(press({ metaKey: true }), true)).toBe(true);
  });

  it("accepts Control-K elsewhere", () => {
    expect(isPaletteKey(press({ ctrlKey: true }), false)).toBe(true);
  });

  it("leaves Control-K alone on a Mac, where text fields use it to delete to the end of the line", () => {
    expect(isPaletteKey(press({ ctrlKey: true }), true)).toBe(false);
  });

  it("ignores Command-K outside a Mac", () => {
    expect(isPaletteKey(press({ metaKey: true }), false)).toBe(false);
  });

  it("accepts a capital K, as with Caps Lock on", () => {
    expect(isPaletteKey(press({ key: "K", metaKey: true }), true)).toBe(true);
  });

  it("ignores Command-K with Shift or Option held", () => {
    expect(isPaletteKey(press({ metaKey: true, shiftKey: true }), true)).toBe(
      false,
    );
    expect(isPaletteKey(press({ metaKey: true, altKey: true }), true)).toBe(
      false,
    );
  });

  it("ignores a plain K, which is typing", () => {
    expect(isPaletteKey(press({}), true)).toBe(false);
  });
});

describe("paletteItems", () => {
  it("offers to connect to a machine while nothing is connected", () => {
    const items = paletteItems(state());

    expect(labels(items)).toContain("Connect to a viam-server");
    expect(labels(items)).not.toContain("Switch machine");
  });

  it("offers no viam-server to connect to while Viam's pages are hidden", () => {
    expect(labels(paletteItems(state({ viam: false })))).not.toContain(
      "Connect to a viam-server",
    );
  });

  it("offers to make a machine where this app keeps them", () => {
    expect(labels(paletteItems(state()))).toContain("New machine");
  });

  it("offers to make no machine where this app keeps none, or while playing back", () => {
    expect(labels(paletteItems(state({ canMake: false })))).not.toContain(
      "New machine",
    );
    expect(labels(paletteItems(state({ playing: true })))).not.toContain(
      "New machine",
    );
  });

  it("offers to switch machine and to disconnect while connected", () => {
    const items = paletteItems(state({ status: connected() }));

    expect(labels(items)).toContain("Switch machine");
    expect(labels(items)).toContain("Disconnect bench:8080");
    expect(labels(items)).not.toContain("Connect to a viam-server");
  });

  it("offers nothing to disconnect from while idle", () => {
    const items = paletteItems(state());

    expect(items.some((item) => item.command.kind === "disconnect")).toBe(
      false,
    );
  });

  it("says Shut down for a machine this app ran", () => {
    const items = paletteItems(
      state({
        status: connected({
          run: { config: "/robot.json", running: true, exit: null },
        }),
      }),
    );

    expect(labels(items)).toContain("Shut down bench:8080");
    expect(labels(items)).not.toContain("Run again /robot.json");
  });

  it("offers to run a machine again once its viam-server has stopped", () => {
    const items = paletteItems(
      state({
        status: connected({
          run: { config: "/robot.json", running: false, exit: "exit 1" },
        }),
      }),
    );

    expect(find(items, "Run again /robot.json").command).toEqual({
      kind: "run-again",
      config: "/robot.json",
    });
  });

  it("lists Stop, with its shortcut, while connected to something that can move", () => {
    const stop = find(
      paletteItems(state({ status: connected() })),
      "Stop everything that can move",
    );

    expect(stop.command).toEqual({ kind: "stop" });
    expect(stop.shortcut).toBe("⌘.");
  });

  it("leaves Stop out when nothing on the machine can move", () => {
    const items = paletteItems(
      state({
        status: connected({
          resources: [
            {
              api: "rdk:component:sensor",
              name: "s",
              plotted: true,
              problem: null,
            },
          ],
        }),
      }),
    );

    expect(items.some((item) => item.command.kind === "stop")).toBe(false);
  });

  it("keeps Stop while the machine is lost and being reconnected", () => {
    const items = paletteItems(
      state({ status: connected({ state: "reconnecting" }) }),
    );

    expect(items.some((item) => item.command.kind === "stop")).toBe(true);
  });

  it("leaves Stop out while still connecting", () => {
    const items = paletteItems(
      state({ status: connected({ state: "connecting" }) }),
    );

    expect(items.some((item) => item.command.kind === "stop")).toBe(false);
  });

  it("names the signal list's toggle for what it will do, with its shortcut", () => {
    const shown = find(paletteItems(state()), "Hide signal list");
    const hidden = find(
      paletteItems(state({ listShown: false, mac: false })),
      "Show signal list",
    );

    expect(shown.shortcut).toBe("⌘B");
    expect(hidden.shortcut).toBe("Ctrl+B");
  });

  it("offers the signal list's toggle only where the list is", () => {
    const labelsOn = (here: PaletteState["here"]) =>
      labels(paletteItems(state({ here })));

    expect(labelsOn("timeline")).toContain("Hide signal list");
    expect(labelsOn("control")).not.toContain("Hide signal list");
    expect(labelsOn("machines")).not.toContain("Hide signal list");
  });

  it("names the shell's toggle for what it will do, with the same key everywhere", () => {
    const shown = find(paletteItems(state({ shell: "shown" })), "Hide shell");
    const hidden = find(
      paletteItems(state({ shell: "hidden", mac: false })),
      "Show shell",
    );

    expect(shown.shortcut).toBe("⌃`");
    expect(hidden.shortcut).toBe("Ctrl+`");
  });

  it("names the assistant's toggle for what it will do, with ⌘I", () => {
    const shown = find(
      paletteItems(state({ assistant: "shown" })),
      "Hide assistant",
    );
    const hidden = find(
      paletteItems(state({ assistant: "hidden", mac: false })),
      "Show assistant",
    );

    expect(shown.shortcut).toBe("⌘I");
    expect(hidden.shortcut).toBe("Ctrl+I");
  });

  it("offers the assistant only with an engine to start it", () => {
    const items = paletteItems(state({ assistant: null }));

    expect(items.some((item) => item.command.kind === "toggle-assistant")).toBe(
      false,
    );
  });

  it("offers the shell only where one can be", () => {
    const items = paletteItems(state({ shell: null }));

    expect(items.some((item) => item.command.kind === "toggle-shell")).toBe(
      false,
    );
  });

  it("offers to go to each place in the sidebar but the one shown", () => {
    const items = paletteItems(
      state({
        here: "control",
        places: ["machines", "timeline", "control", "agents", "recordings"],
      }),
    );
    const places = items.filter((item) => item.group === "places");

    expect(labels(places)).toEqual([
      "Go to Machines",
      "Go to Timeline",
      "Go to Agents",
      "Go to Recordings",
    ]);
    expect(places[0].command).toEqual({ kind: "go", route: "machines" });
  });

  it("lists each component to control, with its kind, and no services", () => {
    const items = paletteItems(state({ status: connected(), drivable: true }));
    const components = items.filter((item) => item.group === "components");

    expect(labels(components)).toEqual(["Control left", "Control imu"]);
    expect(components.map((c) => c.detail)).toEqual([
      "motor",
      "movement sensor",
    ]);
    expect(components[0].command).toEqual({
      kind: "control",
      component: "left",
    });
  });

  it("lists no components while the controls cannot open", () => {
    const items = paletteItems(state({ status: connected(), drivable: false }));

    expect(items.some((item) => item.group === "components")).toBe(false);
  });

  it("lists the machines used before, leaving out the one connected", () => {
    const items = paletteItems(
      state({
        status: connected(),
        recent: [
          recent("bench:8080"),
          recent("cart:8080", { components: ["base", "lidar"] }),
        ],
      }),
    );
    const machines = items.filter((item) => item.group === "machines");

    expect(labels(machines)).toEqual(["Switch to cart:8080"]);
    expect(machines[0].detail).toBe("base, lidar");
    expect(machines[0].command).toEqual({ kind: "connect", to: "cart:8080" });
  });

  it("says Connect to for a machine used before while nothing is connected", () => {
    const items = paletteItems(state({ recent: [recent("cart:8080")] }));

    expect(labels(items)).toContain("Connect to cart:8080");
  });

  it("says Run for a machine this app ran from a configuration file", () => {
    const items = paletteItems(
      state({
        recent: [recent("localhost:8080", { config: "/robot.json" })],
      }),
    );

    expect(find(items, "Run /robot.json").command).toEqual({
      kind: "connect",
      to: "/robot.json",
    });
  });

  it("offers to plot a signal, or to remove one from the plot being edited", () => {
    const items = paletteItems(state());

    expect(labels(items.filter((i) => i.group === "signals"))).toEqual([
      "Remove synthetic/0",
      "Plot synthetic/1",
    ]);
  });

  it("shows a signal's unit beside it", () => {
    const items = paletteItems(
      state({ signals: [signal("left/position", "rev")] }),
    );

    expect(find(items, "Plot left/position").detail).toBe("rev");
  });

  it("says a signal goes on a new plot when the plot being edited is full", () => {
    const full = Array.from(
      { length: MAX_SIGNALS_PER_PLOT },
      (_, i) => `full/${i}`,
    );
    const items = paletteItems(
      state({ layout: layout(full), signals: [signal("extra", "V")] }),
    );

    expect(find(items, "Plot extra").detail).toBe("on a new plot");
  });

  it("offers no signals or plots before there is an arrangement of plots", () => {
    const items = paletteItems(state({ layout: null }));

    expect(items.some((item) => item.group === "signals")).toBe(false);
    expect(labels(items)).not.toContain("Add a plot");
  });

  it("gives every item its own id", () => {
    const items = paletteItems(
      state({
        status: connected(),
        drivable: true,
        recent: [recent("cart:8080")],
      }),
    );

    expect(new Set(items.map((item) => item.id)).size).toBe(items.length);
  });
});

describe("paletteItems, with recordings", () => {
  it("offers to go back to live only while playing back", () => {
    expect(labels(paletteItems(state({ playing: true })))).toContain(
      "Back to live",
    );
    expect(labels(paletteItems(state()))).not.toContain("Back to live");
  });

  it("offers to begin an episode where one can be begun, and to end the one begun", () => {
    expect(labels(paletteItems(state({ episode: null })))).toContain(
      "Begin episode",
    );
    expect(labels(paletteItems(state({ episode: "Episode 4" })))).toContain(
      "End episode Episode 4",
    );
  });

  it("offers no episode with no machine being recorded, or while playing back", () => {
    for (const none of [state(), state({ episode: null, playing: true })]) {
      expect(
        labels(paletteItems(none)).filter((label) => /episode/i.test(label)),
      ).toEqual([]);
    }
  });

  it("leaves the machine alone while playing back, but not Stop", () => {
    const shown = labels(
      paletteItems(
        state({
          status: connected(),
          playing: true,
          recent: [recent("cart:8080")],
        }),
      ),
    );

    expect(
      shown.filter((label) =>
        /Switch|Disconnect|Connect|cart:8080|Stop/.test(label),
      ),
    ).toEqual(["Stop everything that can move"]);
  });
});

describe("arrange", () => {
  const items = paletteItems(
    state({
      status: connected(),
      drivable: true,
      recent: [recent("cart:8080")],
      signals: [
        signal("left/position", "rev"),
        signal("left/velocity", "rpm"),
        signal("imu/angular_velocity/z", "deg/s"),
      ],
    }),
  );

  it("lists actions, places, components, then recent machines, before anything is typed", () => {
    expect(arrange(items, "").map((section) => section.group)).toEqual([
      "actions",
      "places",
      "components",
      "machines",
    ]);
  });

  it("keeps signals out of the list until something is typed", () => {
    const shown = arrange(items, "  ").flatMap((section) => section.items);

    expect(shown.some((item) => item.group === "signals")).toBe(false);
  });

  it("leaves out a group with nothing in it", () => {
    const groups = arrange(
      paletteItems(state({ places: ["timeline"] })),
      "",
    ).map((s) => s.group);

    expect(groups).toEqual(["actions"]);
  });

  it("lists everything that matches in one untitled list once something is typed", () => {
    const sections = arrange(items, "left");

    expect(sections).toHaveLength(1);
    expect(sections[0].group).toBeNull();
    expect(labels(sections[0].items)).toEqual(
      expect.arrayContaining([
        "Control left",
        "Plot left/position",
        "Plot left/velocity",
      ]),
    );
  });

  it("finds a signal from a few letters of each part of its name", () => {
    const [section] = arrange(items, "imu ang vel");

    expect(labels(section.items)[0]).toBe("Plot imu/angular_velocity/z");
  });

  it("puts the closest match first", () => {
    const [section] = arrange(items, "stop");

    expect(labels(section.items)[0]).toBe("Stop everything that can move");
  });

  it("puts a component before its signals when its name is typed", () => {
    const [section] = arrange(items, "left");

    expect(labels(section.items)[0]).toBe("Control left");
  });

  it("orders by the name, not by how long the verb before it is", () => {
    const both = paletteItems(
      state({
        status: connected(),
        drivable: true,
        signals: [signal("imu/x", "m/s²")],
      }),
    );

    const [section] = arrange(both, "imu");

    expect(labels(section.items).slice(0, 2)).toEqual([
      "Control imu",
      "Plot imu/x",
    ]);
  });

  it("finds a signal by the verb as well as its name", () => {
    const [section] = arrange(items, "plot left pos");

    expect(labels(section.items)[0]).toBe("Plot left/position");
  });

  it("finds an item by words it does not show", () => {
    const [section] = arrange(items, "rules");

    expect(labels(section.items)).toEqual(["Go to Agents"]);
  });

  it("finds a component by its kind", () => {
    const [section] = arrange(items, "movement");

    expect(labels(section.items)).toContain("Control imu");
  });

  it("lists nothing when nothing matches", () => {
    expect(arrange(items, "zzzz")).toEqual([]);
  });

  it(`lists at most ${MOST_SHOWN} matches`, () => {
    const many = paletteItems(
      state({
        signals: Array.from({ length: 500 }, (_, i) => signal(`joint${i}/pos`)),
      }),
    );

    const [section] = arrange(many, "joint");

    expect(section.items).toHaveLength(MOST_SHOWN);
  });
});

describe("haystack", () => {
  it("puts the name first, so it decides the order, then the verb and the hidden words", () => {
    const item = find(
      paletteItems(state({ status: connected(), drivable: true })),
      "Control left",
    );

    expect(haystack(item)).toBe("left motor Control");
  });
});

describe("moveHighlight", () => {
  it("moves down a row", () => {
    expect(moveHighlight(0, 3, "ArrowDown")).toBe(1);
  });

  it("moves up a row", () => {
    expect(moveHighlight(2, 3, "ArrowUp")).toBe(1);
  });

  it("wraps from the last row to the first", () => {
    expect(moveHighlight(2, 3, "ArrowDown")).toBe(0);
  });

  it("wraps from the first row to the last", () => {
    expect(moveHighlight(0, 3, "ArrowUp")).toBe(2);
  });

  it("does not move for other keys", () => {
    expect(moveHighlight(1, 3, "ArrowLeft")).toBeNull();
  });

  it("does not move through an empty list", () => {
    expect(moveHighlight(0, 0, "ArrowDown")).toBeNull();
  });
});

describe("plotSignal", () => {
  it("adds a signal to the plot being edited", () => {
    const after = plotSignal(layout(["a"]), "b", "new");

    expect(after.plots).toHaveLength(1);
    expect(after.plots[0].signals.map((s) => s.name)).toEqual(["a", "b"]);
  });

  it("takes a signal out of the plot being edited when it is there", () => {
    const after = plotSignal(layout(["a", "b"]), "a", "new");

    expect(after.plots[0].signals.map((s) => s.name)).toEqual(["b"]);
  });

  it("puts a signal on a new plot when the one being edited is full", () => {
    const full = Array.from({ length: MAX_SIGNALS_PER_PLOT }, (_, i) => `${i}`);

    const after = plotSignal(layout(full), "extra", "new");

    expect(after.plots.map((p) => p.id)).toEqual(["p1", "new"]);
    expect(after.plots[1].signals.map((s) => s.name)).toEqual(["extra"]);
    expect(after.active).toBe("new");
  });

  it("takes a signal out of a full plot rather than making a new one", () => {
    const full = Array.from({ length: MAX_SIGNALS_PER_PLOT }, (_, i) => `${i}`);

    const after = plotSignal(layout(full), "0", "new");

    expect(after.plots).toHaveLength(1);
    expect(after.plots[0].signals).toHaveLength(MAX_SIGNALS_PER_PLOT - 1);
  });

  it("makes a first plot when there are none", () => {
    const after = plotSignal({ plots: [], active: null }, "a", "new");

    expect(after.plots.map((p) => p.id)).toEqual(["new"]);
    expect(after.plots[0].signals.map((s) => s.name)).toEqual(["a"]);
  });

  it("makes a new plot when none is being edited", () => {
    const after = plotSignal({ ...layout(["a"]), active: null }, "b", "new");

    expect(after.plots.map((p) => p.id)).toEqual(["p1", "new"]);
    expect(after.plots[1].signals.map((s) => s.name)).toEqual(["b"]);
  });
});

describe("the Dashboards page's items", () => {
  const board = {
    dashboards: [
      { id: "d1", name: "Overview" },
      { id: "d2", name: "Arm tuning" },
    ],
    shown: "d1",
    focused: "arm1/joint0 and 5 more",
    maximised: false,
  };

  it("offers to add a panel, maximise or close the one with the keyboard, and show the others", () => {
    const items = paletteItems(state({ dashboards: board, mac: true }));
    const verbs = items
      .filter((item) => item.command.kind === "dashboard")
      .map((item) => [item.verb, item.subject, item.shortcut]);

    expect(verbs).toEqual([
      ["Add panel", null, null],
      ["Maximise panel", "arm1/joint0 and 5 more", "⇧⌘↩"],
      ["Close panel", "arm1/joint0 and 5 more", null],
      ["New dashboard", null, null],
      ["Show dashboard", "Arm tuning", null],
    ]);
  });

  it("offers to restore a panel that fills the page, and nothing for a panel when none has the keyboard", () => {
    const restoring = paletteItems(
      state({ dashboards: { ...board, maximised: true } }),
    );
    const unfocused = paletteItems(
      state({ dashboards: { ...board, focused: null } }),
    );

    expect(restoring.some((item) => item.verb === "Restore panel")).toBe(true);
    expect(unfocused.some((item) => item.verb === "Close panel")).toBe(false);
  });

  it("offers nothing of dashboards on another page", () => {
    expect(
      paletteItems(state()).some((item) => item.command.kind === "dashboard"),
    ).toBe(false);
  });
});

describe("runCommand", () => {
  const handlers = () => {
    let shown: Layout = layout(["a"]);
    const on = {
      control: vi.fn(),
      changeLayout: vi.fn((edit: (l: Layout) => Layout) => {
        shown = edit(shown);
      }),
      connect: vi.fn(),
      openMachine: vi.fn(),
      newMachine: vi.fn(),
      disconnect: vi.fn(),
      go: vi.fn(),
      backToLive: vi.fn(),
      beginEpisode: vi.fn(),
      endEpisode: vi.fn(),
      toggleList: vi.fn(),
      toggleShell: vi.fn(),
      toggleAssistant: vi.fn(),
      toggleSidebar: vi.fn(),
      stop: vi.fn(),
      newId: vi.fn(() => "fresh"),
      dashboard: vi.fn(),
      openSource: vi.fn(),
      source: vi.fn(),
      live: vi.fn(),
      shortcuts: vi.fn(),
      update: vi.fn(),
    } satisfies Handlers;
    return { on, layout: () => shown };
  };

  it("hands what is done on a dashboard to the page", () => {
    const { on } = handlers();

    runCommand({ kind: "dashboard", does: { kind: "show", id: "d2" } }, on);

    expect(on.dashboard).toHaveBeenCalledWith({ kind: "show", id: "d2" });
  });

  it("opens the controls for a component", () => {
    const { on } = handlers();

    runCommand({ kind: "control", component: "left" }, on);

    expect(on.control).toHaveBeenCalledWith("left");
  });

  it("plots a signal in the plot being edited", () => {
    const { on, layout: after } = handlers();

    runCommand({ kind: "plot", signal: "b" }, on);

    expect(after().plots[0].signals.map((s) => s.name)).toEqual(["a", "b"]);
  });

  it("adds an empty plot with a fresh id, and makes it the one being edited", () => {
    const { on, layout: after } = handlers();

    runCommand({ kind: "add-plot" }, on);

    expect(after().plots.map((p) => p.id)).toEqual(["p1", "fresh"]);
    expect(after().active).toBe("fresh");
  });

  it("connects to a machine used before", () => {
    const { on } = handlers();

    runCommand({ kind: "connect", to: "cart:8080" }, on);

    expect(on.connect).toHaveBeenCalledWith("cart:8080");
  });

  it("runs a machine again from its configuration file", () => {
    const { on } = handlers();

    runCommand({ kind: "run-again", config: "/robot.json" }, on);

    expect(on.connect).toHaveBeenCalledWith("/robot.json");
  });

  it.each<[Command, keyof Handlers, unknown[]]>([
    [{ kind: "open-machine" }, "openMachine", []],
    [{ kind: "new-machine" }, "newMachine", []],
    [{ kind: "disconnect" }, "disconnect", []],
    [{ kind: "go", route: "agents" }, "go", ["agents"]],
    [{ kind: "back-to-live" }, "backToLive", []],
    [{ kind: "begin-episode" }, "beginEpisode", []],
    [{ kind: "end-episode" }, "endEpisode", []],
    [{ kind: "toggle-list" }, "toggleList", []],
    [{ kind: "toggle-shell" }, "toggleShell", []],
    [{ kind: "toggle-assistant" }, "toggleAssistant", []],
    [{ kind: "toggle-sidebar" }, "toggleSidebar", []],
    [{ kind: "stop" }, "stop", []],
    [{ kind: "open-source", what: "recording" }, "openSource", ["recording"]],
    [{ kind: "open-source", what: "server" }, "openSource", ["server"]],
    [
      { kind: "source", source: "rosbridge", url: "ws://r:9090" },
      "source",
      ["rosbridge", "ws://r:9090"],
    ],
    [
      { kind: "live", does: { kind: "show-topic", topic: "/odom" } },
      "live",
      [{ kind: "show-topic", topic: "/odom" }],
    ],
    [{ kind: "shortcuts" }, "shortcuts", []],
    [{ kind: "update" }, "update", []],
  ])("runs %o through %s", (command, handler, args) => {
    const { on } = handlers();

    runCommand(command, on);

    expect(on[handler]).toHaveBeenCalledWith(...args);
  });
});

describe("the live page's items", () => {
  const live = (change: Partial<LiveShown> = {}): LiveShown => ({
    title: "localhost:8765",
    files: false,
    connected: true,
    canStop: false,
    topics: [
      { topic: "/odom", schema: "nav_msgs/msg/Odometry" },
      { topic: "/raw", schema: "" },
    ],
    topicsShown: true,
    problemsShown: false,
    playing: null,
    ...change,
  });
  const items = (change: Partial<LiveShown> = {}, mac = true) =>
    paletteItems(
      state({ layout: null, here: "live", live: live(change), mac }),
    );
  const liveLabels = (change: Partial<LiveShown> = {}) =>
    items(change)
      .filter((item) => item.command.kind === "live")
      .map((item) => labels([item])[0]);

  it("offers to add a panel, toggle the lists and disconnect while a bridge answers", () => {
    expect(liveLabels()).toEqual([
      "Add panel",
      "Hide topics",
      "Show problems",
      "Disconnect localhost:8765",
      "Show /odom",
      "Show /raw",
    ]);
  });

  it("offers only to close or toggle while a bridge is not reached", () => {
    expect(liveLabels({ connected: false, topics: [] })).toEqual([
      "Hide topics",
      "Show problems",
      "Disconnect localhost:8765",
    ]);
  });

  it("names each list's toggle for what it will do", () => {
    expect(liveLabels({ topicsShown: false, problemsShown: true })).toContain(
      "Show topics",
    );
    expect(liveLabels({ topicsShown: false, problemsShown: true })).toContain(
      "Hide problems",
    );
  });

  it("gives the topics' toggle the platform's ⌘B", () => {
    const toggle = (mac: boolean) =>
      items({}, mac).find((item) => item.id === "action:live-topics")?.shortcut;

    expect(toggle(true)).toBe("⌘B");
    expect(toggle(false)).toBe("Ctrl+B");
  });

  it("offers to export a recording's range only while one is chosen, by Shift-Command-E", () => {
    const exporting = (change: Partial<LiveShown>, mac = true) =>
      items({ files: true, playing: false, ...change }, mac).find(
        (item) => item.id === "action:live-export-range",
      );

    expect(exporting({ hasRange: false })).toBeUndefined();
    expect(exporting({ files: false, playing: null, hasRange: true })).toBe(
      undefined,
    );
    expect(exporting({ hasRange: true })?.command).toEqual({
      kind: "live",
      does: { kind: "export-range" },
    });
    expect([
      exporting({ hasRange: true })?.shortcut,
      exporting({ hasRange: true }, false)?.shortcut,
    ]).toEqual(["⇧⌘E", "Ctrl+Shift+E"]);
  });

  it("offers to export a recording's range as a video only while one is chosen", () => {
    const exporting = (change: Partial<LiveShown>) =>
      items({ files: true, playing: false, ...change }).find(
        (item) => item.id === "action:live-export-video",
      );

    expect(exporting({ hasRange: false })).toBeUndefined();
    expect(exporting({ files: false, playing: null, hasRange: true })).toBe(
      undefined,
    );
    expect(exporting({ hasRange: true })?.command).toEqual({
      kind: "live",
      does: { kind: "export-video" },
    });
  });

  it("offers to ask the assistant about the range of a recording or a live source while one is chosen", () => {
    const asking = (change: Partial<LiveShown>) =>
      items(change).find((item) => item.id === "action:live-ask-range");

    expect(asking({ hasRange: false })).toBeUndefined();
    expect(asking({ hasRange: true, connected: false })).toBeUndefined();
    expect(
      asking({ files: true, playing: false, hasRange: true })?.command,
    ).toEqual({ kind: "live", does: { kind: "ask-range" } });
    expect(liveLabels({ files: false, hasRange: true })).toContain(
      "Ask the assistant about the range",
    );
  });

  it("offers to play or pause a recording, by Space, and to close it", () => {
    expect(liveLabels({ files: true, playing: false })).toContain("Play");
    expect(liveLabels({ files: true, playing: true })).toContain("Pause");
    expect(liveLabels({ files: true, playing: true })).toContain(
      "Close recording localhost:8765",
    );
    expect(
      items({ files: true, playing: true }).find(
        (item) => item.id === "action:live-play",
      )?.shortcut,
    ).toBe("Space");
  });

  it("offers to play a bridge that plays back, as a server with playback control does", () => {
    expect(liveLabels({ files: false, playing: false })).toContain("Play");
  });

  it("offers to stop what this app publishes only where it can, with ⌘.", () => {
    expect(liveLabels()).not.toContain("Stop everything this app publishes");
    const stop = items({ canStop: true }).find(
      (item) => item.id === "action:live-stop",
    );

    expect(stop?.command).toEqual({ kind: "live", does: { kind: "stop" } });
    expect(stop?.shortcut).toBe("⌘.");
  });

  it("shows each topic with its schema, and none for a topic without one", () => {
    const topics = items().filter((item) => item.group === "topics");

    expect(topics.map((t) => [t.subject, t.detail])).toEqual([
      ["/odom", "nav_msgs/msg/Odometry"],
      ["/raw", null],
    ]);
    expect(topics[0]?.command).toEqual({
      kind: "live",
      does: { kind: "show-topic", topic: "/odom" },
    });
  });

  it("offers nothing of the source open off the live page", () => {
    const off = paletteItems(
      state({
        live: live({
          topicsShown: null,
          problemsShown: null,
        }),
      }),
    );

    expect(off.some((item) => item.command.kind === "live")).toBe(false);
  });

  it("keeps topics out of the list until something is typed", () => {
    const sections = arrange(items(), "");

    expect(sections.some((section) => section.group === "topics")).toBe(false);
    expect(labels(arrange(items(), "odom")[0]?.items ?? [])).toContain(
      "Show /odom",
    );
  });
});

describe("the palette's sources", () => {
  const sources = [
    {
      kind: "foxglove" as const,
      url: "ws://localhost:8765",
      title: "localhost:8765",
      detail: "ROS bridge, jazzy",
    },
    {
      kind: "files" as const,
      url: "/runs/a.mcap",
      title: "a.mcap",
      detail: "Recording, 4 topics",
    },
  ];

  it("offers to connect to a bridge or open a recording", () => {
    const items = paletteItems(state());

    expect(find(items, "Connect to a bridge").command).toEqual({
      kind: "open-source",
      what: "bridge",
    });
    expect(find(items, "Open recording").command).toEqual({
      kind: "open-source",
      what: "recording",
    });
    expect(find(items, "Open a recording from a server").command).toEqual({
      kind: "open-source",
      what: "server",
    });
  });

  it("offers no other source while a machine's recording plays back", () => {
    const items = paletteItems(state({ playing: true, sources }));

    expect(labels(items)).not.toContain("Connect to a bridge");
    expect(labels(items)).not.toContain("Open recording");
  });

  it("lists the sources opened before, opening recordings and connecting to bridges", () => {
    const items = paletteItems(state({ sources }));

    expect(find(items, "Connect to localhost:8765").command).toEqual({
      kind: "source",
      source: "foxglove",
      url: "ws://localhost:8765",
    });
    expect(find(items, "Open a.mcap")).toMatchObject({
      group: "sources",
      detail: "Recording, 4 topics",
      command: { kind: "source", source: "files", url: "/runs/a.mcap" },
    });
  });

  it("leaves out the source open now", () => {
    const items = paletteItems(
      state({
        sources,
        live: {
          title: "localhost:8765",
          files: false,
          connected: true,
          canStop: false,
          topics: [],
          topicsShown: null,
          problemsShown: null,
          playing: null,
        },
      }),
    );

    expect(labels(items)).not.toContain("Connect to localhost:8765");
    expect(labels(items)).toContain("Open a.mcap");
  });

  it("finds a source by its address", () => {
    const items = paletteItems(state({ sources }));

    expect(labels(arrange(items, "runs")[0]?.items ?? [])[0]).toBe(
      "Open a.mcap",
    );
  });

  it("lists recent sources after recent machines before anything is typed", () => {
    const items = paletteItems(
      state({ sources, recent: [recent("cart:8080")] }),
    );

    expect(arrange(items, "").map((section) => section.group)).toEqual([
      "actions",
      "places",
      "machines",
      "sources",
    ]);
  });
});

describe("the shortcuts item", () => {
  it("offers every keyboard shortcut, under ?", () => {
    const item = find(paletteItems(state()), "Keyboard shortcuts");

    expect(item.shortcut).toBe("?");
    expect(item.command).toEqual({ kind: "shortcuts" });
  });
});

describe("the sidebar item", () => {
  it("offers to collapse the sidebar while it shows names, under [", () => {
    const item = find(
      paletteItems(state({ sidebar: "names" })),
      "Collapse sidebar",
    );

    expect(item.shortcut).toBe("[");
    expect(item.command).toEqual({ kind: "toggle-sidebar" });
  });

  it("offers to expand the sidebar while it shows only icons", () => {
    const items = paletteItems(state({ sidebar: "icons" }));

    expect(find(items, "Expand sidebar").command).toEqual({
      kind: "toggle-sidebar",
    });
    expect(items.some((item) => item.verb === "Collapse sidebar")).toBe(false);
  });
});

describe("the update item", () => {
  it("offers to restart into a release downloaded and installable now", () => {
    const item = find(
      paletteItems(state({ update: "0.2.0" })),
      "Restart to update to 0.2.0",
    );

    expect(item.command).toEqual({ kind: "update" });
  });

  it("is not offered with no release, or while restarting must wait", () => {
    const verbs = paletteItems(state({ update: null })).map((i) => i.verb);

    expect(verbs.some((verb) => verb.startsWith("Restart to update"))).toBe(
      false,
    );
  });
});
