import { describe, expect, it } from "vitest";
import type { MachineResource, MachineStatus } from "@/lib/datalink/client";
import {
  canMove,
  componentsOf,
  DEMO_SOURCE,
  describeMachine,
  isConfigPath,
  isStopKey,
  keyProblemWords,
  kindOf,
  layoutKeyFor,
  machineFiles,
  menuView,
  normalizeAddress,
  reachFor,
  runWords,
  signalsFrom,
  stopOffered,
  stopProblem,
  viewedSource,
} from "./machine";

const status = (change: Partial<MachineStatus>): MachineStatus => ({
  state: "connected",
  address: "bench:8080",
  problem: null,
  session: true,
  keyId: null,
  keyProblem: null,
  resources: [],
  run: null,
  access: null,
  sampling: null,
  health: null,
  ...change,
});

const resource = (api: string, name = "x"): MachineResource => ({
  api,
  name,
  plotted: true,
  problem: null,
});

describe("viewedSource", () => {
  it("shows the demo before the engine has said anything", () => {
    expect(viewedSource(null)).toBe(DEMO_SOURCE);
  });

  it("shows the demo when no machine is asked for", () => {
    expect(viewedSource(status({ state: "idle", address: null }))).toBe(
      DEMO_SOURCE,
    );
  });

  it("shows the machine while it is still connecting", () => {
    expect(viewedSource(status({ state: "connecting" }))).toBe("bench:8080");
  });

  it("keeps showing the machine while it reconnects", () => {
    expect(viewedSource(status({ state: "reconnecting" }))).toBe("bench:8080");
  });
});

describe("signalsFrom", () => {
  it("keeps only the signals from that source", () => {
    const signals = [
      { id: 0, name: "arm/joint0", unit: "°", source: "" },
      { id: 1, name: "sensor1/a", unit: "", source: "bench:8080" },
    ];

    expect(signalsFrom(signals, "bench:8080").map((s) => s.id)).toEqual([1]);
  });
});

describe("layoutKeyFor", () => {
  it("keeps the demo's arrangement where it was always kept", () => {
    expect(layoutKeyFor(DEMO_SOURCE)).toBe("disrupt.layout.v1");
  });

  it("keeps each machine's arrangement apart", () => {
    expect(layoutKeyFor("bench:8080")).toBe("disrupt.layout.v1:bench:8080");
  });
});

describe("normalizeAddress", () => {
  it("adds viam-server's usual port when none is given", () => {
    expect(normalizeAddress("192.168.1.42")).toBe("192.168.1.42:8080");
  });

  it("keeps a port that is given", () => {
    expect(normalizeAddress("bench.local:9090")).toBe("bench.local:9090");
  });

  it("trims spaces around a pasted address", () => {
    expect(normalizeAddress("  bench.local:9090 \n")).toBe("bench.local:9090");
  });

  it("drops a scheme and a trailing slash pasted from a browser", () => {
    expect(normalizeAddress("http://bench.local:9090/")).toBe(
      "bench.local:9090",
    );
  });

  it("adds the port after a bracketed IPv6 address", () => {
    expect(normalizeAddress("[fe80::1]")).toBe("[fe80::1]:8080");
  });

  it("keeps the port of a bracketed IPv6 address", () => {
    expect(normalizeAddress("[fe80::1]:9090")).toBe("[fe80::1]:9090");
  });

  it("leaves nothing as nothing", () => {
    expect(normalizeAddress("   ")).toBe("");
  });
});

describe("kindOf", () => {
  it("says a component's kind in words", () => {
    expect(kindOf("rdk:component:movement_sensor")).toBe("movement sensor");
  });
});

describe("componentsOf", () => {
  it("leaves out services", () => {
    const resources = [
      resource("rdk:component:motor", "left"),
      resource("rdk:service:motion", "builtin"),
    ];

    expect(componentsOf(resources).map((r) => r.name)).toEqual(["left"]);
  });
});

describe("canMove", () => {
  it.each([
    "arm",
    "base",
    "gantry",
    "gripper",
    "motor",
    "servo",
  ])("says a machine with a %s can move", (kind) => {
    expect(canMove([resource(`rdk:component:${kind}`)])).toBe(true);
  });

  it("says a machine of sensors and cameras cannot move", () => {
    const resources = [
      resource("rdk:component:sensor"),
      resource("rdk:component:camera"),
      resource("rdk:component:movement_sensor"),
    ];

    expect(canMove(resources)).toBe(false);
  });

  it("does not count a service as something that moves", () => {
    expect(canMove([resource("rdk:service:motor")])).toBe(false);
  });
});

describe("stopOffered", () => {
  const motor = resource("rdk:component:motor");

  it("offers Stop while connected to something that can move", () => {
    expect(stopOffered(status({ resources: [motor] }))).toBe(true);
  });

  it("keeps Stop on screen while the machine is lost, since it may still be moving", () => {
    expect(
      stopOffered(status({ state: "reconnecting", resources: [motor] })),
    ).toBe(true);
  });

  it("leaves Stop out while still connecting, before anything was moved", () => {
    expect(
      stopOffered(status({ state: "connecting", resources: [motor] })),
    ).toBe(false);
  });

  it("leaves Stop out when nothing on the machine can move", () => {
    expect(
      stopOffered(
        status({
          state: "reconnecting",
          resources: [resource("rdk:component:sensor")],
        }),
      ),
    ).toBe(false);
  });

  it("leaves Stop out with no machine", () => {
    expect(stopOffered(null)).toBe(false);
    expect(stopOffered(status({ state: "idle", resources: [motor] }))).toBe(
      false,
    );
  });
});

describe("describeMachine", () => {
  it("names the demo when nothing is connected", () => {
    expect(describeMachine(status({ state: "idle", address: null }))).toEqual({
      title: "Demo signals",
      detail: null,
    });
  });

  it("names the machine by its address once connected", () => {
    expect(describeMachine(status({}))).toEqual({
      title: "bench:8080",
      detail: null,
    });
  });

  it("says it is connecting", () => {
    expect(describeMachine(status({ state: "connecting" })).detail).toBe(
      "Connecting…",
    );
  });

  it("says the machine was lost and is being reconnected", () => {
    expect(describeMachine(status({ state: "reconnecting" })).detail).toBe(
      "Lost, reconnecting…",
    );
  });
});

describe("isStopKey", () => {
  const press = (change: Partial<Parameters<typeof isStopKey>[0]>) => ({
    key: ".",
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    ...change,
  });

  it("accepts Command-period on a Mac", () => {
    expect(isStopKey(press({ metaKey: true }), true)).toBe(true);
  });

  it("accepts Control-period elsewhere", () => {
    expect(isStopKey(press({ ctrlKey: true }), false)).toBe(true);
  });

  it("ignores Control-period on a Mac", () => {
    expect(isStopKey(press({ ctrlKey: true }), true)).toBe(false);
  });

  it("ignores a plain period, which belongs to typing", () => {
    expect(isStopKey(press({}), true)).toBe(false);
  });

  it("ignores the shortcut with Shift or Option held", () => {
    expect([
      isStopKey(press({ metaKey: true, shiftKey: true }), true),
      isStopKey(press({ metaKey: true, altKey: true }), true),
    ]).toEqual([false, false]);
  });
});

describe("menuView", () => {
  const calm = { switching: false, tryingKey: false };

  it("offers to connect before the engine has said anything", () => {
    expect(menuView(null, calm)).toBe("connect");
  });

  it("offers to connect when nothing is connected", () => {
    expect(menuView(status({ state: "idle", address: null }), calm)).toBe(
      "connect",
    );
  });

  it("shows the machine once one is asked for", () => {
    expect(menuView(status({ state: "connecting" }), calm)).toBe("machine");
  });

  it("asks for a key when the machine wants one", () => {
    expect(
      menuView(status({ state: "connecting", keyProblem: "needed" }), calm),
    ).toBe("key");
  });

  it("asks for a key even while switching machines", () => {
    expect(
      menuView(status({ state: "connecting", keyProblem: "refused" }), {
        switching: true,
        tryingKey: false,
      }),
    ).toBe("key");
  });

  it("keeps the key fields while a key just given is tried", () => {
    expect(
      menuView(status({ state: "connecting" }), {
        switching: false,
        tryingKey: true,
      }),
    ).toBe("key");
  });

  it("lets the key fields go once the key worked", () => {
    expect(
      menuView(status({ state: "connected" }), {
        switching: false,
        tryingKey: true,
      }),
    ).toBe("machine");
  });

  it("lets the key fields go when something other than the key went wrong", () => {
    expect(
      menuView(status({ state: "connecting", problem: "could not reach" }), {
        switching: false,
        tryingKey: true,
      }),
    ).toBe("machine");
  });

  it("offers to connect elsewhere when switching machines", () => {
    expect(
      menuView(status({ state: "connected" }), {
        switching: true,
        tryingKey: false,
      }),
    ).toBe("connect");
  });
});

describe("keyProblemWords", () => {
  it("asks for a key when none was given", () => {
    expect(keyProblemWords(status({ keyProblem: "needed" }))).toBe(
      "Needs an API key to connect.",
    );
  });

  it("says the key was refused when it was", () => {
    expect(keyProblemWords(status({ keyProblem: "refused" }))).toMatch(
      /^Refused that API key/,
    );
  });
});

describe("isConfigPath", () => {
  it.each([
    "/home/me/robot.json",
    "~/robots/arm",
    "./machine.json",
    "../machine.json",
    "machine.JSON",
  ])("takes %j for a file to run", (typed) => {
    expect(isConfigPath(typed)).toBe(true);
  });

  it.each([
    "192.168.1.42:8080",
    "rover-main.abc123.viam.cloud",
    "localhost",
    "",
  ])("takes %j for an address", (typed) => {
    expect(isConfigPath(typed)).toBe(false);
  });
});

describe("runWords", () => {
  it("says nothing for a machine this app did not start", () => {
    expect(runWords(status({}))).toBeNull();
  });

  it("names the file a running machine was started from", () => {
    expect(
      runWords(
        status({
          run: { config: "/robots/a.json", running: true, exit: null },
        }),
      ),
    ).toBe("Run by Disrupt from /robots/a.json");
  });

  it("says how a machine that stopped by itself ended", () => {
    expect(
      runWords(
        status({
          run: { config: "/a.json", running: false, exit: "exit status: 1" },
        }),
      ),
    ).toBe("viam-server stopped (exit status: 1). Its log says why.");
  });
});

describe("reachFor", () => {
  it("runs a configuration file", () => {
    expect(reachFor("  ~/robots/arm.json ")).toEqual({
      kind: "run",
      config: "~/robots/arm.json",
    });
  });

  it("connects to an address, with the usual port when none is typed", () => {
    expect(reachFor("bench")).toEqual({
      kind: "connect",
      address: "bench:8080",
    });
  });

  it("asks for nothing when nothing was typed", () => {
    expect(reachFor("   ")).toEqual({ kind: "nothing" });
  });
});

describe("machineFiles", () => {
  const base: MachineStatus = {
    state: "connected",
    address: "pi:8080",
    problem: null,
    session: true,
    keyId: null,
    keyProblem: null,
    resources: [],
    run: null,
    access: null,
    sampling: null,
    health: null,
  };
  const access = {
    service: "disrupt",
    logFile: "/var/log/viam.log",
    logProblem: null,
    configFile: "/etc/viam.json",
    configProblem: null,
    editable: true,
    editProblem: null,
  };

  it("offers everything for a machine this app runs", () => {
    expect(
      machineFiles({
        ...base,
        run: { config: "/m.json", running: true, exit: null },
      }),
    ).toEqual({ log: true, config: true, editProblem: null });
  });

  it("offers nothing for a machine with neither run nor access", () => {
    expect(machineFiles(base)).toEqual({
      log: false,
      config: false,
      editProblem: null,
    });
    expect(machineFiles(null).log).toBe(false);
  });

  it("offers what the access service serves", () => {
    expect(machineFiles({ ...base, access })).toEqual({
      log: true,
      config: true,
      editProblem: null,
    });
  });

  it("offers no log when viam-server writes none", () => {
    const files = machineFiles({
      ...base,
      access: { ...access, logFile: null, logProblem: "no log file" },
    });

    expect(files.log).toBe(false);
    expect(files.config).toBe(true);
  });

  it("says why the configuration may not be changed", () => {
    expect(
      machineFiles({
        ...base,
        access: {
          ...access,
          editable: false,
          editProblem: "from Viam's cloud",
        },
      }).editProblem,
    ).toBe("from Viam's cloud");
  });

  it("offers nothing once the machine is let go", () => {
    expect(machineFiles({ ...base, state: "idle", access }).config).toBe(false);
  });
});

describe("stopProblem", () => {
  it("says nothing when every motion service ended its teleop", () => {
    expect(
      stopProblem({ teleop: [{ service: "builtin", problem: null }] }),
    ).toBe(null);
    expect(stopProblem({ teleop: [] })).toBe(null);
  });

  it("names each service that did not, with what it answered", () => {
    expect(
      stopProblem({
        teleop: [
          { service: "builtin", problem: null },
          { service: "planner", problem: "DoCommand failed: unknown command" },
          { service: "slow", problem: "did not answer within 1000 ms" },
        ],
      }),
    ).toBe(
      "Teleop not ended on planner: DoCommand failed: unknown command; slow: did not answer within 1000 ms",
    );
  });
});
