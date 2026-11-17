import { describe, expect, it } from "vitest";
import type {
  HealthChange,
  MachineHealth,
  ModuleHealth,
  PartHealth,
} from "@/lib/datalink/client";
import {
  changeWords,
  failingComponents,
  failingCount,
  failingModules,
  failingParts,
  failingWords,
  healthMarks,
  healthOf,
  partStateWords,
  restartedModules,
  restartWords,
  sinceWords,
  whatItIs,
} from "./health";

const part = (
  name: string,
  state: PartHealth["state"],
  api = "rdk:component:motor",
): PartHealth => ({
  api,
  name,
  state,
  error: state === "unhealthy" ? `${name} is broken` : null,
  sinceMs: 1_000,
});

const module = (
  name: string,
  state: ModuleHealth["state"],
  restarts = 0,
): ModuleHealth => ({
  name,
  state,
  error: state === "unhealthy" ? "exited" : null,
  failures: state === "unhealthy" ? 1 : 0,
  restarts,
  sinceMs: null,
});

const health = (
  parts: PartHealth[],
  modules: ModuleHealth[] = [],
): MachineHealth => ({ starting: false, parts, modules });

const change = (more: Partial<HealthChange>): HealthChange => ({
  tNs: 50n,
  api: "rdk:component:motor",
  name: "motor1",
  change: "failed",
  error: null,
  ...more,
});

describe("failingParts", () => {
  it("lists only what failed, components before services", () => {
    const failed = failingParts(
      health([
        part("planner", "unhealthy", "rdk:service:motion"),
        part("left", "ready"),
        part("right", "unhealthy"),
      ]),
    );

    expect(failed.map((p) => p.name)).toEqual(["right", "planner"]);
  });

  it("does not count a part still being built, or being removed, as failed", () => {
    expect(
      failingParts(
        health([
          part("a", "configuring"),
          part("b", "unconfigured"),
          part("c", "removing"),
        ]),
      ),
    ).toEqual([]);
  });

  it("lists nothing before viam-server has said", () => {
    expect(failingParts(null)).toEqual([]);
  });
});

describe("failingComponents", () => {
  it("leaves out services", () => {
    const failed = failingComponents(
      health([
        part("planner", "unhealthy", "rdk:service:motion"),
        part("right", "unhealthy"),
      ]),
    );

    expect(failed.map((p) => p.name)).toEqual(["right"]);
  });
});

describe("failingModules", () => {
  it("lists modules that failed, not ones starting or ready", () => {
    const failed = failingModules(
      health(
        [],
        [
          module("a", "unhealthy"),
          module("b", "starting"),
          module("c", "ready"),
        ],
      ),
    );

    expect(failed.map((m) => m.name)).toEqual(["a"]);
  });
});

describe("failingCount", () => {
  it("counts failed parts and modules together", () => {
    expect(
      failingCount(
        health(
          [part("left", "unhealthy"), part("right", "ready")],
          [module("a", "unhealthy")],
        ),
      ),
    ).toBe(2);
  });
});

describe("failingWords", () => {
  it("says how many failed, and nothing when none did", () => {
    expect(failingWords(2)).toBe("2 failing");
    expect(failingWords(0)).toBeNull();
  });
});

describe("healthOf", () => {
  it("finds a part by its kind and name", () => {
    const known = health([part("m", "ready"), part("m", "unhealthy", "x:y:z")]);

    expect(healthOf(known, "x:y:z", "m")?.state).toBe("unhealthy");
    expect(healthOf(known, "rdk:component:motor", "n")).toBeNull();
    expect(healthOf(null, "rdk:component:motor", "m")).toBeNull();
  });
});

describe("partStateWords", () => {
  it("says nothing about a part that is ready", () => {
    expect(partStateWords(part("m", "ready"))).toBeNull();
  });

  it("names a failed part and one still being built", () => {
    expect(partStateWords(part("m", "unhealthy"))).toBe("Failed");
    expect(partStateWords(part("m", "configuring"))).toBe("Starting");
    expect(partStateWords(part("m", "unconfigured"))).toBe("Starting");
  });
});

describe("restartWords", () => {
  it("says how often a module was started again", () => {
    expect(restartWords(0)).toBeNull();
    expect(restartWords(1)).toBe("Restarted once since connecting");
    expect(restartWords(3)).toBe("Restarted 3 times since connecting");
  });
});

describe("restartedModules", () => {
  it("lists modules restarted that are not failing now, which say so already", () => {
    const restarted = restartedModules(
      health(
        [],
        [
          module("a", "ready", 2),
          module("b", "unhealthy", 1),
          module("c", "ready"),
        ],
      ),
    );

    expect(restarted.map((m) => m.name)).toEqual(["a"]);
  });
});

describe("sinceWords", () => {
  it("gives the time of day to the second", () => {
    expect(sinceWords(Date.UTC(2026, 10, 17, 14, 2, 31))).toMatch(
      /^since \d\d:\d\d:31$/,
    );
  });

  it("says nothing without a time", () => {
    expect(sinceWords(null)).toBeNull();
  });
});

describe("whatItIs", () => {
  it("names a part by its kind and a module as one", () => {
    expect(
      whatItIs(part("m", "unhealthy", "rdk:component:movement_sensor")),
    ).toBe("movement sensor");
    expect(whatItIs(module("d", "unhealthy"))).toBe("module");
  });
});

describe("changeWords", () => {
  it("says why a part failed", () => {
    expect(changeWords(change({ error: "no encoder" }))).toBe(
      "motor1 failed: no encoder",
    );
  });

  it("names a module as one", () => {
    expect(
      changeWords(change({ api: null, name: "disrupt", change: "restarted" })),
    ).toBe("Module disrupt restarted");
  });

  it("says a part recovered", () => {
    expect(changeWords(change({ change: "recovered" }))).toBe(
      "motor1 recovered",
    );
  });
});

describe("healthMarks", () => {
  it("places each change in the window and says which were failures", () => {
    const marks = healthMarks(
      [
        change({ tNs: 25n }),
        change({ tNs: 75n, change: "recovered" }),
        change({ tNs: 150n }),
      ],
      0n,
      100n,
    );

    expect(marks).toEqual([
      { tNs: 25n, fraction: 0.25, failed: true, words: "motor1 failed" },
      {
        tNs: 75n,
        fraction: 0.75,
        failed: false,
        words: "motor1 recovered",
      },
    ]);
  });

  it("places nothing in a window with no length", () => {
    expect(healthMarks([change({})], 50n, 50n)).toEqual([]);
  });
});
