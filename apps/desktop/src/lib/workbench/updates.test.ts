import { describe, expect, it } from "vitest";
import type { MachineStatus } from "@/lib/datalink/client";
import {
  CHECK_EVERY_MS,
  FIRST_CHECK_MS,
  type FoundUpdate,
  restartHeld,
  restartToUpdate,
  type Timers,
  type Updater,
  type UpdateState,
  updateWords,
  watchForUpdates,
} from "./updates";

/** Timers that run only when told to, so a test can say how long has passed. */
function fakeTimers() {
  const waiting: { run: () => void; ms: number; id: number }[] = [];
  let next = 0;
  const timers: Timers = {
    set: (run, ms) => {
      waiting.push({ run, ms, id: ++next });
      return next;
    },
    clear: (handle) => {
      const at = waiting.findIndex((w) => w.id === handle);
      if (at >= 0) waiting.splice(at, 1);
    },
  };
  return {
    timers,
    /** The delays asked for and not yet run. */
    delays: () => waiting.map((w) => w.ms),
    /** Runs the earliest timer and lets what it started settle. */
    async fire() {
      const first = waiting.shift();
      if (!first) throw new Error("no timer waiting");
      first.run();
      for (let i = 0; i < 10; i++) await Promise.resolve();
    },
  };
}

function found(
  version = "0.2.0",
  fails: Partial<Record<"download" | "install", Error>> = {},
) {
  const done: string[] = [];
  const update: FoundUpdate = {
    version,
    download: async () => {
      done.push("download");
      if (fails.download) throw fails.download;
    },
    install: async () => {
      done.push("install");
      if (fails.install) throw fails.install;
    },
  };
  return { update, done };
}

function updater(answers: (() => Promise<FoundUpdate | null>)[]) {
  const asked: number[] = [];
  let restarts = 0;
  const it: Updater = {
    check: () => {
      asked.push(asked.length);
      const answer = answers.shift();
      return answer ? answer() : Promise.resolve(null);
    },
    restart: async () => {
      restarts++;
    },
  };
  return { it, asked, restarts: () => restarts };
}

const status = (change: Partial<MachineStatus>): MachineStatus =>
  ({
    state: "connected",
    address: "bench:8080",
    problem: null,
    session: true,
    keyId: null,
    keyProblem: null,
    resources: [],
    ...change,
  }) as MachineStatus;

const ARM = [
  { name: "arm", api: "rdk:component:arm" },
] as MachineStatus["resources"];
const CAMERA = [
  { name: "cam", api: "rdk:component:camera" },
] as MachineStatus["resources"];

describe("watchForUpdates", () => {
  it("should first ask a while after the app starts, not at once", () => {
    const clock = fakeTimers();
    const { it: u, asked } = updater([]);

    watchForUpdates(u, () => {}, clock.timers);

    expect([asked.length, clock.delays()]).toEqual([0, [FIRST_CHECK_MS]]);
  });

  it("should download a newer release and hand it over once downloaded", async () => {
    const clock = fakeTimers();
    const release = found("0.2.0");
    const { it: u } = updater([async () => release.update]);
    const ready: string[] = [];

    watchForUpdates(u, (f) => ready.push(f.version), clock.timers);
    await clock.fire();

    expect([release.done, ready]).toEqual([["download"], ["0.2.0"]]);
  });

  it("should stop asking once a release is ready", async () => {
    const clock = fakeTimers();
    const { it: u } = updater([async () => found().update]);

    watchForUpdates(u, () => {}, clock.timers);
    await clock.fire();

    expect(clock.delays()).toEqual([]);
  });

  it("should ask again later when this is the newest", async () => {
    const clock = fakeTimers();
    const { it: u } = updater([async () => null]);

    watchForUpdates(u, () => {}, clock.timers);
    await clock.fire();

    expect(clock.delays()).toEqual([CHECK_EVERY_MS]);
  });

  it("should say nothing and ask again later when asking fails", async () => {
    const clock = fakeTimers();
    const { it: u } = updater([
      async () => {
        throw new Error("offline");
      },
    ]);
    const ready: string[] = [];

    watchForUpdates(u, (f) => ready.push(f.version), clock.timers);
    await clock.fire();

    expect([ready, clock.delays()]).toEqual([[], [CHECK_EVERY_MS]]);
  });

  it("should hand over nothing when the download fails, and ask again later", async () => {
    const clock = fakeTimers();
    const bad = found("0.2.0", {
      download: new Error("signature does not match"),
    });
    const { it: u } = updater([async () => bad.update]);
    const ready: string[] = [];

    watchForUpdates(u, (f) => ready.push(f.version), clock.timers);
    await clock.fire();

    expect([ready, clock.delays()]).toEqual([[], [CHECK_EVERY_MS]]);
  });

  it("should find a release on a later ask", async () => {
    const clock = fakeTimers();
    const { it: u } = updater([
      async () => null,
      async () => found("0.3.0").update,
    ]);
    const ready: string[] = [];

    watchForUpdates(u, (f) => ready.push(f.version), clock.timers);
    await clock.fire();
    await clock.fire();

    expect(ready).toEqual(["0.3.0"]);
  });

  it("should stop asking when stopped", () => {
    const clock = fakeTimers();
    const { it: u } = updater([]);

    const stop = watchForUpdates(u, () => {}, clock.timers);
    stop();

    expect(clock.delays()).toEqual([]);
  });

  it("should not hand over a download that ends after it was stopped", async () => {
    const clock = fakeTimers();
    let finish: () => void = () => {};
    const slow: FoundUpdate = {
      version: "0.2.0",
      download: () => new Promise((resolve) => (finish = resolve)),
      install: async () => {},
    };
    const { it: u } = updater([async () => slow]);
    const ready: string[] = [];

    const stop = watchForUpdates(u, (f) => ready.push(f.version), clock.timers);
    await clock.fire();
    stop();
    finish();
    for (let i = 0; i < 10; i++) await Promise.resolve();

    expect(ready).toEqual([]);
  });
});

describe("restartHeld", () => {
  it("should hold while a machine that can move is connected", () => {
    expect(restartHeld(status({ resources: ARM }), null)).toBe(true);
  });

  it("should hold while such a machine is lost and being reached again", () => {
    expect(
      restartHeld(status({ state: "reconnecting", resources: ARM }), null),
    ).toBe(true);
  });

  it("should not hold for a machine with nothing that moves", () => {
    expect(restartHeld(status({ resources: CAMERA }), null)).toBe(false);
  });

  it("should not hold with no machine", () => {
    expect(restartHeld(null, null)).toBe(false);
  });

  it("should hold while a ROS source this app can publish on is open", () => {
    expect([
      restartHeld(null, { kind: "foxglove", state: "connected" }),
      restartHeld(null, { kind: "rosbridge", state: "reconnecting" }),
    ]).toEqual([true, true]);
  });

  it("should not hold for a recording, or a source closed", () => {
    expect([
      restartHeld(null, { kind: "files", state: "connected" }),
      restartHeld(null, { kind: null, state: "idle" }),
    ]).toEqual([false, false]);
  });
});

describe("restartToUpdate", () => {
  it("should install, then restart", async () => {
    const release = found();
    const u = updater([]);
    const states: UpdateState[] = [];

    await restartToUpdate(release.update, u.it, false, (s) => states.push(s));

    expect([release.done, u.restarts(), states]).toEqual([
      ["install"],
      1,
      [{ kind: "installing", version: "0.2.0" }],
    ]);
  });

  it("should do nothing while held", async () => {
    const release = found();
    const u = updater([]);
    const states: UpdateState[] = [];

    await restartToUpdate(release.update, u.it, true, (s) => states.push(s));

    expect([release.done, u.restarts(), states]).toEqual([[], 0, []]);
  });

  it("should say why, and not restart, when installing fails", async () => {
    const release = found("0.2.0", { install: new Error("permission denied") });
    const u = updater([]);
    const states: UpdateState[] = [];

    await restartToUpdate(release.update, u.it, false, (s) => states.push(s));

    expect([u.restarts(), states.at(-1)]).toEqual([
      0,
      { kind: "failed", version: "0.2.0", reason: "permission denied" },
    ]);
  });
});

describe("updateWords", () => {
  it("should say nothing while there is nothing to do", () => {
    expect(updateWords({ kind: "none" }, false)).toBeNull();
  });

  it("should offer the restart when a release is ready", () => {
    expect(updateWords({ kind: "ready", version: "0.2.0" }, false)).toEqual({
      text: "Version 0.2.0 is ready",
      action: "Restart to update",
    });
  });

  it("should offer no restart while held, and say what lets it", () => {
    expect(updateWords({ kind: "ready", version: "0.2.0" }, true)).toEqual({
      text: "Version 0.2.0 is ready. Disconnect to restart.",
      action: null,
    });
  });

  it("should say why it failed and offer it again", () => {
    expect(
      updateWords(
        { kind: "failed", version: "0.2.0", reason: "disk full" },
        false,
      ),
    ).toEqual({
      text: "Could not update to 0.2.0: disk full",
      action: "Try again",
    });
  });
});
