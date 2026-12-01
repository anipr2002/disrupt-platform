import { describe, expect, it } from "vitest";
import { workerSource } from "./runtime";

/** Runs a worker's source here, as a worker would, and gives what it posts. */
function start(javascript: string) {
  const posted: unknown[] = [];
  const scope: Record<string, unknown> & {
    onmessage: ((event: { data: unknown }) => void) | null;
  } = {
    onmessage: null,
    postMessage: (message: unknown) => posted.push(message),
    fetch: () => "reached",
  };
  // Node allows evaluating text; the app's window does not, which is why the worker is
  // made from a blob: address there.
  new Function("self", workerSource(javascript))(scope);
  const send = (events: unknown[], globals: unknown = {}) => {
    scope.onmessage?.({ data: { events, globals } });
    return posted.at(-1);
  };
  return { posted, scope, send };
}

describe("a user script's worker", () => {
  it("says it is ready, then answers each batch with each event's output", () => {
    const { posted, send } = start(
      `exports.default = (event) => ({ data: event.message.data * 2 });`,
    );

    const ran = send([{ message: { data: 2 } }, { message: { data: 5 } }]);

    expect(posted[0]).toEqual({ ready: true, error: null, logs: [] });
    expect(ran).toMatchObject({
      outputs: [
        { index: 0, message: { data: 4 } },
        { index: 1, message: { data: 10 } },
      ],
      logs: [],
      errors: [],
    });
  });

  it("writes byte arrays as base64 and other typed arrays and bigints as numbers", () => {
    const { send } = start(
      `exports.default = () => ({ data: new Uint8Array([1, 2, 255, 0]), f: new Float32Array([0.5]), n: 7n });`,
    );

    const ran = send([{}]) as { outputs: { message: unknown }[] };

    expect(ran.outputs[0].message).toEqual({
      data: "AQL/AA==",
      f: [0.5],
      n: 7,
    });
  });

  it("keeps what the script logs and what it throws, and carries on", () => {
    const { posted, send } = start(
      `log("read"); exports.default = (event) => { log({ at: event.i }); if (event.i === 1) throw new Error("bad " + event.i); return { ok: event.i }; };`,
    );

    const ran = send([{ i: 0 }, { i: 1 }, { i: 2 }]);

    expect((posted[0] as { logs: unknown[] }).logs).toEqual(["read"]);
    expect(ran).toMatchObject({
      outputs: [
        { index: 0, message: { ok: 0 } },
        { index: 2, message: { ok: 2 } },
      ],
      logs: [{ at: 0 }, { at: 1 }, { at: 2 }],
      errors: ["Error: bad 1"],
    });
  });

  it("gives the script the dashboard's variables and leaves out nothing returned", () => {
    const { send } = start(
      `exports.default = (event, globals) => globals.skip ? undefined : { v: globals.gain };`,
    );

    expect(send([{}], { gain: 3 })).toMatchObject({
      outputs: [{ index: 0, message: { v: 3 } }],
    });
    expect(send([{}], { skip: true })).toMatchObject({ outputs: [] });
  });

  it("gives the script no way to reach the network", () => {
    const { send } = start(
      `exports.default = () => ({ fetch: typeof fetch, socket: typeof WebSocket });`,
    );

    expect(send([{}])).toMatchObject({
      outputs: [{ message: { fetch: "undefined", socket: "undefined" } }],
    });
  });

  it("says why a script cannot be read", () => {
    const { posted } = start(
      `require("./markers"); exports.default = () => 1;`,
    );

    expect(posted[0]).toMatchObject({
      ready: true,
      error: "Error: User script required unknown module: './markers'",
    });
  });
});
