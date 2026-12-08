/**
 * The dashboard's user scripts, run: compiled against the source's types, each run in
 * a worker of its own on its inputs as the source plays or arrives, and what each
 * returns handed back to Rust as a message of its output topic, for every panel to read
 * (`disrupt_live::scripts`).
 *
 * A loop asks the `user_scripts` processor for what arrived since it last asked
 * (`take.ts`), so the scripts are given messages as fast as they get through them and
 * no faster; it wants a script's inputs only while some panel wants its output, as
 * Foxglove subscribes. When the processors start over (a seek, another source), every
 * script starts over from nothing, as Foxglove's do. What each script logs and throws,
 * and its compile errors, are kept for the User Scripts panel.
 *
 * Everything that reaches outside (the data link, the compiler's worker, the scripts'
 * workers) comes through `RuntimeIo`, so the rules here are tested in Node.
 */

import type { UserNode } from "@/lib/dashboard/layout";
import type { Compiled, Diagnostic, UserScript } from "./compile";
import type { Ran, Ready } from "./runtime";
import { workerSource } from "./runtime";
import { type InputEvent, readTake, timeNs } from "./take";
import { generateTypesLib, type SourceTypes } from "./types-lib";

/** A script's worker, as the runtime drives it. */
export interface ScriptWorker {
  post(message: unknown): void;
  onmessage: ((data: unknown) => void) | null;
  terminate(): void;
}

/** Everything the runtime reaches outside itself. */
export interface RuntimeIo {
  /** The source's topics and types (`user_scripts`, `{"types":true}`). */
  types(): Promise<SourceTypes>;
  /** What arrived of the topics wanted (`user_scripts`, `{"take":true}`). */
  take(): Promise<ArrayBuffer>;
  /** The topics the scripts read now. */
  want(topics: readonly string[]): void;
  /** The output topics the scripts write; for each, null or why it was refused. */
  outputs(
    outputs: readonly { topic: string; schemaName: string; schema: string }[],
  ): Promise<(string | null)[]>;
  /** What the scripts returned, for the processors of the epoch given. */
  send(
    epoch: number,
    messages: readonly { topic: string; logTimeNs: bigint; message: unknown }[],
  ): Promise<number>;
  /** Compiles scripts against `typesLib` (in the compiler's worker). */
  compile(
    scripts: readonly UserScript[],
    typesLib: string,
  ): Promise<Compiled[]>;
  /** Starts a worker running `source`. */
  worker(source: string): ScriptWorker;
  /** Waits `ms` milliseconds. */
  sleep(ms: number): Promise<void>;
}

/** One line a script logged. */
export interface LogLine {
  /** While being read, or while running on a message. */
  source: "registerScript" | "processMessage";
  value: unknown;
}

/** How one script stands. */
export interface ScriptState {
  name: string;
  /** Compile errors and warnings, then what it threw while running, newest last. */
  diagnostics: Diagnostic[];
  logs: LogLine[];
  inputs: string[];
  output: string;
  outputDatatype: string;
  /** Whether it runs: compiled, read and its output taken. */
  running: boolean;
  /** Messages it was given and outputs it returned since it last started. */
  given: number;
  returned: number;
  /** Time spent in it per message, on average, in milliseconds. */
  msPerMessage: number | null;
  /** How long compiling all the scripts took, in milliseconds. */
  compileMs: number | null;
}

/** The most log lines kept per script; the oldest go first. */
export const MOST_LOGS = 500;
/** The most errors kept per script from running it. */
export const MOST_RUN_ERRORS = 50;
/** How long a batch may run before its script is said to be stuck and stopped. */
export const STUCK_MS = 5_000;
/** How long to wait between takes while no script's output is wanted. */
export const IDLE_MS = 250;
/** How often the source's types are looked at again, for scripts to compile against. */
export const TYPES_EVERY_MS = 2_000;

interface Running {
  id: string;
  compiled: Compiled;
  source: string;
  worker: ScriptWorker | null;
  /** Answers awaited from the worker, oldest first. */
  waiting: ((data: unknown) => void)[];
}

const error = (source: string, message: string): Diagnostic => ({
  severity: 8,
  message,
  source,
});

/** The dashboard's user scripts, run. */
export class ScriptRuntime {
  private scripts: Record<string, UserNode> = {};
  private globals: Record<string, unknown> = {};
  private states = new Map<string, ScriptState>();
  private running = new Map<string, Running>();
  private listeners = new Set<() => void>();
  private typesKey = "";
  private typesLib = generateTypesLib({ topics: [], datatypes: {} });
  private topics = new Set<string>();
  private stale = true;
  private restarts: number | null = null;
  private wanted: string[] = [];
  private typesAt = Number.NEGATIVE_INFINITY;
  private stopped = false;
  private looping: Promise<void> | null = null;
  /** Messages left out so far because the scripts did not keep up. */
  dropped = 0;

  constructor(
    private readonly io: RuntimeIo,
    private readonly now: () => number = () => performance.now(),
  ) {}

  /** Runs these scripts from now on, compiling them again. */
  setScripts(scripts: Readonly<Record<string, UserNode>>): void {
    this.scripts = { ...scripts };
    this.stale = true;
    for (const id of [...this.states.keys()]) {
      if (!(id in scripts)) this.states.delete(id);
    }
    this.tell();
    this.start();
  }

  /** The dashboard's variables, given to each script as its second argument. */
  setGlobals(globals: Readonly<Record<string, unknown>>): void {
    this.globals = { ...globals };
  }

  /** How each script stands, by id. */
  state(): ReadonlyMap<string, ScriptState> {
    return this.states;
  }

  /** Calls `listener` when how a script stands changes; gives back how to stop. */
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Compiles `script` against the source's types without running it. */
  check(script: UserScript): Promise<Compiled> {
    return this.io.compile([script], this.typesLib).then(([one]) => one);
  }

  /** Stops every script and the loop, and takes their output topics back. */
  dispose(): void {
    this.stopped = true;
    for (const running of this.running.values()) running.worker?.terminate();
    this.running.clear();
    this.io.want([]);
    this.io.outputs([]).catch(() => {
      // The data link is gone, and the scripts' topics with it.
    });
  }

  /** Waits for the loop to end, after `dispose`. For tests. */
  async ended(): Promise<void> {
    await this.looping;
  }

  private tell(): void {
    // A new map, so a React store sees the change.
    this.states = new Map(this.states);
    for (const listener of this.listeners) listener();
  }

  private change(
    id: string,
    change: (state: ScriptState) => ScriptState,
  ): void {
    const now = this.states.get(id);
    if (!now) return;
    this.states.set(id, change(now));
  }

  private start(): void {
    if (this.looping || this.stopped) return;
    this.looping = this.loop().finally(() => {
      this.looping = null;
    });
  }

  private async loop(): Promise<void> {
    while (!this.stopped) {
      try {
        await this.round();
      } catch {
        // The data link went or the source changed under a request: try again shortly.
        await this.io.sleep(IDLE_MS);
      }
    }
  }

  /** One turn: compile if needed, then take what arrived and run the scripts on it. */
  private async round(): Promise<void> {
    if (this.now() - this.typesAt >= TYPES_EVERY_MS) {
      this.typesAt = this.now();
      const types = await this.io.types();
      const key = JSON.stringify(types);
      if (key !== this.typesKey) {
        this.typesKey = key;
        this.typesLib = generateTypesLib(types);
        this.topics = new Set(types.topics.map((t) => t.name));
        this.stale = true;
      }
    }
    if (this.stale) {
      this.stale = false;
      await this.rebuild();
    }
    if (this.stopped) return;
    const wanted = new Set(this.wanted);
    const inputs = new Set<string>();
    for (const running of this.running.values()) {
      if (wanted.has(running.compiled.output)) {
        for (const input of running.compiled.inputs) inputs.add(input);
      }
    }
    this.io.want([...inputs].sort());
    const take = readTake(await this.io.take());
    if (this.stopped) return;
    this.wanted = take.wanted;
    this.dropped = take.dropped;
    if (this.restarts !== null && take.restarts !== this.restarts) {
      this.restartAll();
    }
    this.restarts = take.restarts;
    if (take.events.length > 0) {
      await this.run(take.epoch, take.events);
    } else if (inputs.size === 0) {
      await this.io.sleep(IDLE_MS);
    }
  }

  /** Compiles every script, takes their outputs and starts their workers. */
  private async rebuild(): Promise<void> {
    for (const running of this.running.values()) running.worker?.terminate();
    this.running.clear();
    const ids = Object.keys(this.scripts);
    const started = this.now();
    const compiled = await this.io.compile(
      ids.map((id) => ({
        name: this.scripts[id].name,
        sourceCode: this.scripts[id].sourceCode,
      })),
      this.typesLib,
    );
    const compileMs = this.now() - started;
    const ok: { id: string; compiled: Compiled }[] = [];
    const outputs = new Map<string, string>();
    ids.forEach((id, at) => {
      const one = compiled[at];
      const diagnostics = [...one.diagnostics];
      for (const input of one.inputs) {
        if (!this.topics.has(input)) {
          diagnostics.push(
            error(
              "InputTopicsChecker",
              `Input "${input}" is not yet available`,
            ),
          );
        }
      }
      if (one.output) {
        const other = outputs.get(one.output);
        if (other !== undefined) {
          diagnostics.push(
            error(
              "OutputTopicChecker",
              `Output "${one.output}" must be unique`,
            ),
          );
        } else outputs.set(one.output, id);
      }
      this.states.set(id, {
        name: this.scripts[id].name,
        diagnostics,
        logs: this.states.get(id)?.logs ?? [],
        inputs: one.inputs,
        output: one.output,
        outputDatatype: one.outputDatatype,
        running: false,
        given: 0,
        returned: 0,
        msPerMessage: null,
        compileMs,
      });
      if (!diagnostics.some((d) => d.severity === 8)) {
        ok.push({ id, compiled: one });
      }
    });
    const taken = await this.io.outputs(
      ok.map(({ compiled }) => ({
        topic: compiled.output,
        schemaName: compiled.outputDatatype,
        schema: compiled.outputSchema,
      })),
    );
    ok.forEach(({ id, compiled }, at) => {
      const refused = taken[at];
      if (refused) {
        this.change(id, (state) => ({
          ...state,
          diagnostics: [
            ...state.diagnostics,
            error("OutputTopicChecker", refused),
          ],
        }));
        return;
      }
      const running: Running = {
        id,
        compiled,
        source: workerSource(compiled.javascript, compiled.modules),
        worker: null,
        waiting: [],
      };
      this.running.set(id, running);
    });
    await Promise.all([...this.running.values()].map((r) => this.boot(r)));
    this.tell();
  }

  /** Starts `running`'s worker and waits for its script to be read. */
  private async boot(running: Running): Promise<void> {
    running.worker?.terminate();
    running.waiting = [];
    const worker = this.io.worker(running.source);
    running.worker = worker;
    worker.onmessage = (data) => running.waiting.shift()?.(data);
    const ready = (await this.answer(running)) as Ready | null;
    if (!ready) return;
    this.change(running.id, (state) => ({
      ...state,
      running: ready.error === null,
      logs: keep(
        state.logs,
        ready.logs.map((value) => ({
          source: "registerScript" as const,
          value,
        })),
        MOST_LOGS,
      ),
      diagnostics:
        ready.error === null
          ? state.diagnostics
          : [...state.diagnostics, error("Runtime", ready.error)],
    }));
    if (ready.error !== null) {
      worker.terminate();
      this.running.delete(running.id);
    }
  }

  /** The worker's next answer, or null when it took longer than `STUCK_MS`. */
  private answer(running: Running): Promise<unknown | null> {
    return new Promise((resolve) => {
      let done = false;
      const timer = setTimeout(() => {
        if (done) return;
        done = true;
        running.worker?.terminate();
        running.worker = null;
        this.running.delete(running.id);
        this.change(running.id, (state) => ({
          ...state,
          running: false,
          diagnostics: [
            ...state.diagnostics,
            error(
              "Runtime",
              `Stopped: it ran for more than ${STUCK_MS / 1000} s without finishing`,
            ),
          ],
        }));
        this.tell();
        resolve(null);
      }, STUCK_MS);
      running.waiting.push((data) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve(data);
      });
    });
  }

  /** Starts every script over from nothing, as after a seek. */
  private restartAll(): void {
    for (const running of this.running.values()) {
      void this.boot(running);
      this.change(running.id, (state) => ({ ...state, given: 0, returned: 0 }));
    }
    this.tell();
  }

  /** Runs each script on its inputs among `events` and sends back what they return. */
  private async run(epoch: number, events: InputEvent[]): Promise<void> {
    const sent: { topic: string; logTimeNs: bigint; message: unknown }[] = [];
    await Promise.all(
      [...this.running.values()].map(async (running) => {
        const inputs = new Set(running.compiled.inputs);
        const mine = events.filter((event) => inputs.has(event.topic));
        if (mine.length === 0 || !running.worker) return;
        running.worker.post({ events: mine, globals: this.globals });
        const ran = (await this.answer(running)) as Ran | null;
        if (!ran) return;
        for (const output of ran.outputs) {
          sent.push({
            topic: running.compiled.output,
            logTimeNs: timeNs(mine[output.index].receiveTime),
            message: output.message,
          });
        }
        this.change(running.id, (state) => {
          const given = state.given + mine.length;
          const ms =
            state.msPerMessage === null
              ? ran.ms / mine.length
              : (state.msPerMessage * state.given + ran.ms) / given;
          return {
            ...state,
            given,
            returned: state.returned + ran.outputs.length,
            msPerMessage: ms,
            logs: keep(
              state.logs,
              ran.logs.map((value) => ({
                source: "processMessage" as const,
                value,
              })),
              MOST_LOGS,
            ),
            diagnostics:
              ran.errors.length === 0
                ? state.diagnostics
                : keepErrors(state.diagnostics, ran.errors),
          };
        });
      }),
    );
    this.tell();
    if (sent.length > 0) {
      sent.sort((a, b) =>
        a.logTimeNs < b.logTimeNs ? -1 : a.logTimeNs > b.logTimeNs ? 1 : 0,
      );
      await this.io.send(epoch, sent);
    }
  }
}

/** `kept` with `more` after it, the newest `most`. */
function keep<T>(kept: readonly T[], more: readonly T[], most: number): T[] {
  if (more.length === 0) return kept as T[];
  return [...kept, ...more].slice(-most);
}

/** `diagnostics` with what a script threw while running, the newest few. */
function keepErrors(
  diagnostics: readonly Diagnostic[],
  errors: readonly string[],
) {
  const compiled = diagnostics.filter((d) => d.source !== "Runtime");
  const run = diagnostics.filter((d) => d.source === "Runtime");
  return [
    ...compiled,
    ...keep(
      run,
      errors.map((message) => error("Runtime", message)),
      MOST_RUN_ERRORS,
    ),
  ];
}
