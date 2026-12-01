import { describe, expect, it } from "vitest";
import type { MachineStatus, MadeMachine } from "@/lib/datalink/client";
import {
  DEMO_ID,
  machineRows,
  matchRows,
  nextMachineName,
  pathParts,
  probeTargets,
} from "./home";
import type { RecentMachine } from "./recent-machines";

const NOW = new Date(2026, 10, 17, 12, 0).getTime();

const recent = (more: Partial<RecentMachine>): RecentMachine => ({
  address: "localhost:18080",
  keyId: null,
  components: ["motor1"],
  seenAt: NOW - 5 * 60_000,
  config: null,
  ...more,
});

const status = (more: Partial<MachineStatus>): MachineStatus => ({
  state: "connected",
  address: "localhost:18080",
  problem: null,
  keyProblem: null,
  keyId: null,
  session: true,
  resources: [],
  run: null,
  access: null,
  sampling: null,
  health: null,
  ...more,
});

const ids = (rows: ReturnType<typeof machineRows>) => rows.map((r) => r.id);

const made = (name: string, more: Partial<MadeMachine> = {}): MadeMachine => ({
  name,
  config: `/data/machines/${name}.json`,
  address: "localhost:8080",
  components: ["motor-1"],
  problem: null,
  ...more,
});

describe("machineRows", () => {
  it("lists only the demo when no machine is known", () => {
    const rows = machineRows([], null, NOW);

    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({
      id: DEMO_ID,
      title: "Demo signals",
      reach: "demo",
    });
  });

  it("lists known machines newest first, the demo last", () => {
    const rows = machineRows(
      [recent({ address: "a:8080" }), recent({ address: "b:8080" })],
      null,
      NOW,
    );

    expect(ids(rows)).toEqual(["a:8080", "b:8080", DEMO_ID]);
  });

  it("says how each known machine is reached and when it was last", () => {
    const [byAddress, byFile] = machineRows(
      [
        recent({ keyId: "key-1" }),
        recent({ config: "/robots/arm.json", seenAt: 0 }),
      ],
      null,
      NOW,
    );

    expect(byAddress).toMatchObject({
      reach: "address",
      keyed: true,
      when: "5 min ago",
      components: ["motor1"],
      state: null,
    });
    expect(byFile).toMatchObject({
      id: "/robots/arm.json",
      title: "/robots/arm.json",
      reach: "config",
      when: null,
    });
  });

  it("puts the connected machine first, with where it stands and what is on it now", () => {
    const rows = machineRows(
      [recent({ address: "a:8080" }), recent({})],
      status({
        resources: [
          {
            api: "rdk:component:arm",
            name: "arm1",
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
      }),
      NOW,
    );

    expect(ids(rows)).toEqual(["localhost:18080", "a:8080", DEMO_ID]);
    expect(rows[0]).toMatchObject({
      state: "connected",
      when: null,
      components: ["arm1"],
      problem: null,
    });
  });

  it("lists a machine being reached for the first time", () => {
    const rows = machineRows(
      [],
      status({
        state: "connecting",
        address: "localhost:1",
        problem: "could not reach localhost:1",
      }),
      NOW,
    );

    expect(rows[0]).toMatchObject({
      id: "localhost:1",
      state: "connecting",
      problem: "could not reach localhost:1",
      components: [],
    });
  });

  it("keeps what was on a known machine while it is still being reached", () => {
    const [open] = machineRows(
      [recent({ keyId: "key-1" })],
      status({ state: "reconnecting" }),
      NOW,
    );

    expect(open).toMatchObject({
      state: "reconnecting",
      components: ["motor1"],
      keyed: true,
    });
  });

  it("names a machine this app runs by its file, not its address", () => {
    const [open] = machineRows(
      [],
      status({
        run: { config: "/robots/arm.json", running: true, exit: null },
      }),
      NOW,
    );

    expect(open).toMatchObject({ id: "/robots/arm.json", reach: "config" });
  });

  it("says when a machine wants an API key or refused one", () => {
    const wanting = machineRows(
      [],
      status({ state: "connecting", keyProblem: "needed", problem: "x" }),
      NOW,
    );
    const refusing = machineRows(
      [],
      status({ state: "connecting", keyProblem: "refused" }),
      NOW,
    );

    expect(wanting[0].problem).toBe("Needs an API key");
    expect(refusing[0].problem).toBe("Refused the API key");
  });

  it("leaves nothing open when the engine is idle", () => {
    const rows = machineRows(
      [recent({})],
      status({ state: "idle", address: null }),
      NOW,
    );

    expect(rows.every((row) => row.state === null)).toBe(true);
  });
});

describe("machines this app made", () => {
  it("lists them by name after the machines opened before, before the demo", () => {
    const rows = machineRows(
      [recent({ address: "a:8080" })],
      null,
      NOW,
      new Map(),
      [made("arm"), made("base")],
    );

    expect(rows.map((r) => r.title)).toEqual([
      "a:8080",
      "arm",
      "base",
      "Demo signals",
    ]);
    expect(rows[1]).toMatchObject({
      id: "/data/machines/arm.json",
      reach: "made",
      when: null,
      up: null,
    });
  });

  it("lists one opened before once, where its last opening puts it, by its name", () => {
    const rows = machineRows(
      [
        recent({ address: "b:8080" }),
        recent({ config: "/data/machines/arm.json", components: ["old"] }),
      ],
      null,
      NOW,
      new Map(),
      [made("arm", { components: ["motor-1", "camera-1"] })],
    );

    expect(rows.map((r) => r.title)).toEqual(["b:8080", "arm", "Demo signals"]);
    // What its file says now, which is what it starts with next.
    expect(rows[1]).toMatchObject({
      reach: "made",
      components: ["motor-1", "camera-1"],
      when: "5 min ago",
    });
  });

  it("calls the open one by its name", () => {
    const rows = machineRows(
      [],
      status({
        address: "localhost:8080",
        run: {
          config: "/data/machines/arm.json",
          running: true,
          exit: null,
        },
      }),
      NOW,
      new Map(),
      [made("arm")],
    );

    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatchObject({
      title: "arm",
      reach: "made",
      state: "connected",
    });
  });

  it("says what is wrong with one whose file is not a configuration", () => {
    const [row] = machineRows([], null, NOW, new Map(), [
      made("arm", { address: null, problem: "not JSON" }),
    ]);

    expect(row.problem).toBe("not JSON");
  });

  it("is never asked whether it answers: it runs only while this app runs it", () => {
    const rows = machineRows([], null, NOW, new Map(), [made("arm")]);

    expect(probeTargets(rows)).toEqual([]);
  });

  it("is found by its name", () => {
    const rows = machineRows([], null, NOW, new Map(), [
      made("bench arm"),
      made("rover"),
    ]);

    expect(matchRows(rows, "bench").map((r) => r.title)).toEqual(["bench arm"]);
  });
});

describe("nextMachineName", () => {
  it("starts at machine-1", () => {
    expect(nextMachineName([])).toBe("machine-1");
  });

  it("takes the first number no machine has, ignoring case", () => {
    expect(nextMachineName(["Machine-1", "machine-3", "arm"])).toBe(
      "machine-2",
    );
  });
});

describe("matchRows", () => {
  const rows = machineRows(
    [
      recent({ address: "cart:8080", components: ["left", "right"] }),
      recent({ address: "arm:8080", components: ["shoulder"] }),
    ],
    null,
    NOW,
  );

  it("lists everything while nothing is typed", () => {
    expect(ids(matchRows(rows, "  "))).toEqual(["cart:8080", "arm:8080", ""]);
  });

  it("narrows to a machine by its name or a component's", () => {
    expect(ids(matchRows(rows, "CART"))).toEqual(["cart:8080"]);
    expect(ids(matchRows(rows, "shoulder"))).toEqual(["arm:8080"]);
  });

  it("finds the demo by its name", () => {
    expect(ids(matchRows(rows, "demo"))).toEqual([DEMO_ID]);
  });

  it("keeps the machine open now, whatever is typed", () => {
    const open = machineRows(
      [recent({ address: "cart:8080" })],
      status({ address: "cart:8080", state: "connecting" }),
      NOW,
    );

    expect(ids(matchRows(open, "zzz"))).toEqual(["cart:8080"]);
  });
});

describe("up or not", () => {
  const known = [
    recent({ address: "cart:8080" }),
    recent({ address: "arm:8080" }),
    recent({ address: "localhost:8080", config: "/robots/arm.json" }),
  ];

  it("says whether each machine reached by address answered", () => {
    const rows = machineRows(
      known,
      null,
      NOW,
      new Map([
        ["cart:8080", true],
        ["arm:8080", false],
        ["localhost:8080", true],
      ]),
    );

    expect(rows.map((row) => row.up)).toEqual([true, false, null, null]);
  });

  it("knows nothing before the first answer", () => {
    expect(machineRows(known, null, NOW).map((row) => row.up)).toEqual([
      null,
      null,
      null,
      null,
    ]);
  });

  it("asks only about machines reached by address and not open", () => {
    const rows = machineRows(
      known,
      status({ address: "cart:8080", state: "connected" }),
      NOW,
    );

    expect(probeTargets(rows)).toEqual(["arm:8080"]);
  });
});

describe("pathParts", () => {
  it("should part a path into its folder, slash kept, and its file's name", () => {
    expect(pathParts("/private/tmp/run-1/machine.json")).toEqual({
      folder: "/private/tmp/run-1/",
      name: "machine.json",
    });
  });

  it("should give a bare name no folder", () => {
    expect(pathParts("arm.json")).toEqual({ folder: "", name: "arm.json" });
  });
});
