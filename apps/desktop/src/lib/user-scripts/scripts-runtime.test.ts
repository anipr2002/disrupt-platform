import { afterEach, describe, expect, it, vi } from "vitest";
import { compile, type UserScript } from "./compile";
import {
  type RuntimeIo,
  ScriptRuntime,
  type ScriptWorker,
  STUCK_MS,
} from "./scripts-runtime";
import { TAKE_MAGIC, type Take } from "./take";
import type { SourceTypes } from "./types-lib";

const TYPES: SourceTypes = {
  topics: [{ name: "/demo/sine", schemaName: "std_msgs/Float64" }],
  datatypes: {
    "std_msgs/Float64": {
      definitions: [
        { name: "data", type: "float64", isArray: false, isComplex: false },
      ],
    },
  },
};

const script = (body: string, output = "/studio_script/out"): UserScript => ({
  name: "Script",
  sourceCode: `import { Input } from "./types";
export const inputs = ["/demo/sine"];
export const output = "${output}";
${body}
`,
});

const DOUBLED = script(
  `export default function script(event: Input<"/demo/sine">): { data: number } {
  return { data: event.message.data * 2 };
}`,
);

/** A take's bytes, as the processor writes them. */
function encode(take: Partial<Take>): ArrayBuffer {
  const header = new TextEncoder().encode(
    JSON.stringify({
      epoch: 1,
      restarts: 1,
      wanted: [],
      dropped: 0,
      events: [],
      ...take,
    }),
  );
  const out = new ArrayBuffer(8 + header.length);
  const view = new DataView(out);
  view.setUint32(0, TAKE_MAGIC, true);
  view.setUint32(4, header.length, true);
  new Uint8Array(out, 8).set(header);
  return out;
}

const sine = (sec: number, data: number) => ({
  topic: "/demo/sine",
  receiveTime: { sec, nsec: 0 },
  datatype: "std_msgs/Float64",
  message: { data },
});

/** A worker run here: the runtime's source evaluated as a worker would run it. */
function nodeWorker(source: string): ScriptWorker {
  const worker: ScriptWorker = {
    onmessage: null,
    post: (message) =>
      queueMicrotask(() =>
        scope.onmessage?.({ data: structuredClone(message) }),
      ),
    terminate: () => {
      worker.onmessage = null;
    },
  };
  const scope: Record<string, unknown> & {
    onmessage: ((event: { data: unknown }) => void) | null;
  } = {
    onmessage: null,
    postMessage: (message: unknown) =>
      queueMicrotask(() => worker.onmessage?.(structuredClone(message))),
  };
  new Function("self", source)(scope);
  return worker;
}

/** The data link and workers, played by the test. */
function io(takes: Partial<Take>[], options: { refuse?: string } = {}) {
  const sent: { epoch: number; messages: unknown[] }[] = [];
  const wants: string[][] = [];
  const outputs: unknown[][] = [];
  let taken = 0;
  const fake: RuntimeIo = {
    types: async () => TYPES,
    take: async () => {
      const next = takes[taken];
      taken += 1;
      if (next === undefined) {
        // Nothing more: the test is over.
        await new Promise((resolve) => setTimeout(resolve, 5));
        return encode({ restarts: takes.at(-1)?.restarts ?? 1 });
      }
      return encode(next);
    },
    want: (topics) => wants.push([...topics]),
    outputs: async (list) => {
      outputs.push([...list]);
      return list.map(() => options.refuse ?? null);
    },
    send: async (epoch, messages) => {
      sent.push({ epoch, messages: [...messages] });
      return messages.length;
    },
    compile: async (scripts, typesLib) =>
      scripts.map((one) => compile(one, typesLib)),
    worker: nodeWorker,
    sleep: () => new Promise((resolve) => setTimeout(resolve, 1)),
  };
  return {
    fake,
    sent,
    wants,
    outputs,
    taken: () => taken,
  };
}

/** Runs `runtime` until `done` holds or a second passes. */
async function until(done: () => boolean) {
  const deadline = Date.now() + 2000;
  while (!done()) {
    if (Date.now() > deadline) throw new Error("timed out");
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
}

let runtime: ScriptRuntime | null = null;
afterEach(async () => {
  runtime?.dispose();
  await runtime?.ended();
  runtime = null;
  vi.useRealTimers();
});

describe("running the dashboard's user scripts", () => {
  it("takes its output with the schema its type gives and sends back what it returns", async () => {
    const world = io([
      { wanted: ["/studio_script/out"] },
      {
        epoch: 4,
        wanted: ["/studio_script/out"],
        events: [sine(1, 2), sine(2, 3)],
      },
    ]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({ s1: DOUBLED });
    await until(() => world.sent.length > 0);

    expect(world.outputs[0]).toEqual([
      {
        topic: "/studio_script/out",
        schemaName: "Script",
        schema: '{"type":"object","properties":{"data":{"type":"number"}}}',
      },
    ]);
    expect(world.sent[0]).toEqual({
      epoch: 4,
      messages: [
        {
          topic: "/studio_script/out",
          logTimeNs: 1_000_000_000n,
          message: { data: 4 },
        },
        {
          topic: "/studio_script/out",
          logTimeNs: 2_000_000_000n,
          message: { data: 6 },
        },
      ],
    });
    expect(runtime.state().get("s1")).toMatchObject({
      running: true,
      given: 2,
      returned: 2,
      diagnostics: [],
    });
  });

  it("wants a script's inputs only while some panel wants its output", async () => {
    const world = io([
      { wanted: [] },
      { wanted: ["/studio_script/out"] },
      { wanted: [] },
    ]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({ s1: DOUBLED });
    await until(() => world.taken() >= 5);

    // Each take says what is wanted, which the next round wants the inputs of.
    expect(world.wants.slice(0, 4)).toEqual([[], [], ["/demo/sine"], []]);
  });

  it("starts a script over from nothing when the processors start over", async () => {
    const counter = script(
      `let n = 0;
export default function script(event: Input<"/demo/sine">): { n: number } {
  n += 1;
  return { n };
}`,
    );
    const wanted = ["/studio_script/out"];
    const world = io([
      { wanted },
      { wanted, restarts: 1, events: [sine(1, 0), sine(2, 0)] },
      { wanted, restarts: 2, events: [sine(1, 0)] },
    ]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({ s1: counter });
    await until(() => world.sent.length >= 2);

    const counts = world.sent.flatMap((s) =>
      s.messages.map((m) => (m as { message: { n: number } }).message.n),
    );
    expect(counts).toEqual([1, 2, 1]);
  });

  it("does not run a script with a type error, and says where it is", async () => {
    const world = io([{ wanted: [] }]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({
      s1: script(
        `export default function script(event: Input<"/demo/sine">): { data: number } {
  return { data: event.message.nope };
}`,
      ),
    });
    await until(() => runtime?.state().get("s1")?.compileMs != null);

    const state = runtime.state().get("s1");
    expect(state?.running).toBe(false);
    expect(state?.diagnostics[0]).toMatchObject({
      source: "Typescript",
      line: 5,
    });
    expect(world.outputs[0]).toEqual([]);
  });

  it("says an input the source does not have is not yet available", async () => {
    const world = io([{ wanted: [] }]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({
      s1: {
        name: "Elsewhere",
        sourceCode: `export const inputs = ["/nowhere"];
export const output = "/out";
export default function script(event: any): { a: number } { return { a: 1 }; }`,
      },
    });
    await until(() => runtime?.state().get("s1")?.compileMs != null);

    expect(runtime.state().get("s1")?.diagnostics).toContainEqual(
      expect.objectContaining({
        message: 'Input "/nowhere" is not yet available',
      }),
    );
  });

  it("says why its output was refused and does not run it", async () => {
    const world = io([{ wanted: [] }], {
      refuse: 'Output topic "/demo/sine" is already present in the data source',
    });
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({ s1: DOUBLED });
    await until(
      () => (runtime?.state().get("s1")?.diagnostics.length ?? 0) > 0,
    );

    expect(runtime.state().get("s1")).toMatchObject({
      running: false,
      diagnostics: [
        {
          source: "OutputTopicChecker",
          message:
            'Output topic "/demo/sine" is already present in the data source',
        },
      ],
    });
  });

  it("keeps what a script logs and throws while running, and runs on", async () => {
    const wanted = ["/studio_script/out"];
    const world = io([
      { wanted },
      { wanted, events: [sine(1, -1), sine(2, 1)] },
    ]);
    runtime = new ScriptRuntime(world.fake);

    runtime.setScripts({
      s1: script(
        `export default function script(event: Input<"/demo/sine">): { data: number } {
  log("saw", event.message.data);
  if (event.message.data < 0) throw new Error("negative");
  return { data: 1 };
}`,
      ),
    });
    await until(() => world.sent.length > 0);

    const state = runtime.state().get("s1");
    expect(state?.logs.map((l) => l.value)).toEqual(["saw", -1, "saw", 1]);
    expect(state?.diagnostics).toEqual([
      expect.objectContaining({
        source: "Runtime",
        message: "Error: negative",
      }),
    ]);
    expect(world.sent[0].messages).toHaveLength(1);
  });

  it("stops a script that runs too long and says so", async () => {
    const wanted = ["/studio_script/out"];
    const world = io([{ wanted }, { wanted, events: [sine(1, 0)] }]);
    // A worker that is read but never answers a batch, as one stuck in a loop.
    world.fake.worker = (source) => {
      const worker = nodeWorker(source);
      worker.post = () => {};
      return worker;
    };
    vi.useFakeTimers({ shouldAdvanceTime: true });
    runtime = new ScriptRuntime(world.fake);
    runtime.setScripts({ s1: DOUBLED });
    await until(() => world.taken() >= 2);

    await vi.advanceTimersByTimeAsync(STUCK_MS + 10);

    expect(runtime.state().get("s1")).toMatchObject({ running: false });
    expect(runtime.state().get("s1")?.diagnostics.at(-1)?.message).toContain(
      "ran for more than 5 s",
    );
  });
});
