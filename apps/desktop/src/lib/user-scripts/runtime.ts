/**
 * Running a compiled user script: one worker each, made from a `blob:` address holding
 * the runtime below and the script's JavaScript, since the window's policy lets a page
 * start workers from `blob:` addresses but evaluate no text as code (`script-src
 * 'self'`, no `unsafe-eval`). Inside, the worker keeps that policy, so the script cannot
 * evaluate text either, and it is given no way to reach the network.
 *
 * The worker is told `{events, globals}` (events in log-time order) and answers
 * `{outputs, logs, errors, ms}`: each event's output, in JSON a topic of the data link
 * carries (a `Uint8Array` as base64, as Foxglove's JSON encoding writes bytes; other
 * typed arrays as arrays; a `bigint` as a number), what it logged and what it threw.
 * Started again, the worker starts the script from nothing, as Foxglove does on a seek.
 */

/** What a script returned for one event. */
export interface Output {
  /** Its event's place in the batch. */
  index: number;
  message: unknown;
}

/** What a worker answers for a batch of events. */
export interface Ran {
  outputs: Output[];
  logs: unknown[];
  errors: string[];
  /** Time spent in the script, in milliseconds. */
  ms: number;
}

/** What a worker says once its script has been read. */
export interface Ready {
  ready: true;
  /** What the script threw while being read, if it did. */
  error: string | null;
  logs: unknown[];
}

/**
 * The worker's whole runtime. Runs in the worker as written (`Function.prototype.
 * toString`), so it must reach nothing outside itself.
 */
export function runtimeMain(
  scope: {
    postMessage(message: unknown): void;
    onmessage: ((event: { data: unknown }) => void) | null;
    [name: string]: unknown;
  },
  define: (
    exports: Record<string, unknown>,
    require: (id: string) => unknown,
    log: (...args: unknown[]) => void,
  ) => void,
  helpers: Record<
    string,
    (exports: Record<string, unknown>, require: (id: string) => unknown) => void
  > = {},
): void {
  // Nothing a script needs reaches outside the worker: each way out is taken from the
  // worker's scope and from every prototype behind it, so it cannot be found again
  // through `Object.getPrototypeOf(self)`. The script's own names for them are shadowed
  // too (`workerSource`).
  for (const name of CLOSED) {
    for (
      let owner: object | null = scope;
      owner !== null;
      owner = Object.getPrototypeOf(owner)
    ) {
      if (!Object.hasOwn(owner, name)) continue;
      try {
        Object.defineProperty(owner, name, {
          value: undefined,
          configurable: false,
          writable: false,
        });
      } catch {
        // Not configurable: shadowed by name all the same.
      }
    }
  }

  const BASE64 =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const base64 = (bytes: Uint8Array): string => {
    let out = "";
    let i = 0;
    for (; i + 2 < bytes.length; i += 3) {
      const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      out +=
        BASE64[(n >> 18) & 63] +
        BASE64[(n >> 12) & 63] +
        BASE64[(n >> 6) & 63] +
        BASE64[n & 63];
    }
    const left = bytes.length - i;
    if (left === 1) {
      const n = bytes[i] << 16;
      out += `${BASE64[(n >> 18) & 63]}${BASE64[(n >> 12) & 63]}==`;
    } else if (left === 2) {
      const n = (bytes[i] << 16) | (bytes[i + 1] << 8);
      out += `${BASE64[(n >> 18) & 63]}${BASE64[(n >> 12) & 63]}${BASE64[(n >> 6) & 63]}=`;
    }
    return out;
  };

  /** `value` as JSON can carry it. */
  const wire = (value: unknown, depth: number): unknown => {
    if (depth > 64) throw new Error("A script's output is nested too deeply");
    if (typeof value === "bigint") return Number(value);
    if (typeof value !== "object" || value === null) return value;
    if (value instanceof Uint8Array || value instanceof Uint8ClampedArray) {
      return base64(value as Uint8Array);
    }
    if (ArrayBuffer.isView(value)) {
      return Array.from(value as unknown as ArrayLike<number | bigint>, (n) =>
        typeof n === "bigint" ? Number(n) : n,
      );
    }
    if (Array.isArray(value)) return value.map((v) => wire(v, depth + 1));
    const out: Record<string, unknown> = {};
    for (const [key, v] of Object.entries(value)) {
      if (typeof v === "function") continue;
      out[key] = wire(v, depth + 1);
    }
    return out;
  };

  const hasFunction = (value: unknown, depth: number): boolean => {
    if (typeof value === "function") return true;
    if (typeof value !== "object" || value === null || depth > 32) return false;
    return Object.values(value).some((v) => hasFunction(v, depth + 1));
  };

  let logs: unknown[] = [];
  const log = (...args: unknown[]) => {
    if (args.some((a) => hasFunction(a, 0))) {
      throw new Error("Cannot invoke log() with a function argument");
    }
    logs.push(...args.map((a) => wire(a, 0)));
  };
  scope.log = log;

  // Modules of types only, and each helper module once it is first required. A helper
  // is named `./time`, `./time.ts` or `./time.js`.
  const modules: Record<string, unknown> = {
    types: {},
    generatedTypes: {},
    "@foxglove/schemas": {},
  };
  const require = (id: string): unknown => {
    const key = id.startsWith("./")
      ? id.slice(2).replace(/\.(ts|js)$/, "")
      : id;
    if (!(key in modules) && Object.hasOwn(helpers, key)) {
      const helperExports: Record<string, unknown> = {};
      modules[key] = helperExports;
      helpers[key](helperExports, require);
    }
    if (key in modules) return modules[key];
    throw new Error(`User script required unknown module: '${id}'`);
  };

  const exports: Record<string, unknown> = {};
  let error: string | null = null;
  try {
    define(exports, require, log);
    if (typeof exports.default !== "function") {
      error = "Your script must default export a function";
    }
  } catch (thrown) {
    error = String(thrown);
  }
  scope.postMessage({ ready: true, error, logs });
  logs = [];
  const run = exports.default as (event: unknown, globals: unknown) => unknown;

  scope.onmessage = (event) => {
    const { events, globals } = event.data as {
      events: unknown[];
      globals: unknown;
    };
    const outputs: { index: number; message: unknown }[] = [];
    const errors: string[] = [];
    const started = performance.now();
    events.forEach((input, index) => {
      try {
        const returned = run(input, globals);
        if (returned !== undefined && returned !== null) {
          outputs.push({ index, message: wire(returned, 0) });
        }
      } catch (thrown) {
        errors.push(String(thrown));
      }
    });
    const ms = performance.now() - started;
    scope.postMessage({ outputs, logs, errors, ms });
    logs = [];
  };
}

/** The ways out of a worker a script is not given. */
export const CLOSED = [
  "fetch",
  "XMLHttpRequest",
  "WebSocket",
  "WebTransport",
  "EventSource",
  "importScripts",
  "indexedDB",
  "caches",
  "BroadcastChannel",
] as const;

/**
 * The whole worker for a script compiled to `javascript` (CommonJS), with the helper
 * modules it may require compiled to `modules` (`Compiled.modules`).
 */
export function workerSource(
  javascript: string,
  modules: Readonly<Record<string, string>> = {},
): string {
  const helpers = Object.entries(modules)
    .map(
      ([name, js]) =>
        `${JSON.stringify(name)}: function (exports, require, log, ${CLOSED.join(", ")}) {\n${js}\n}`,
    )
    .join(",\n");
  return `"use strict";
const CLOSED = ${JSON.stringify(CLOSED)};
(${runtimeMain.toString()})(self, function (exports, require, log, ${CLOSED.join(", ")}) {
${javascript}
}, {
${helpers}
});
`;
}
