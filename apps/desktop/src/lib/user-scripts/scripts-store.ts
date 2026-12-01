/**
 * The dashboard's user scripts as panels reach them (`PanelScripts` in
 * `src/panels/context.ts`): what the dashboard keeps, changed through here and kept
 * with it, and how each one runs. It owns the runtime (`scripts-runtime.ts`), made when
 * the dashboard first has a script and let go of when it has none, so a dashboard
 * without scripts never loads TypeScript's compiler.
 */

import type { UserNode } from "@/lib/dashboard/layout";
import type { Compiled, UserScript } from "./compile";
import type { ScriptRuntime, ScriptState } from "./scripts-runtime";

/** User scripts, by id. */
export type UserNodes = Readonly<Record<string, UserNode>>;

const NO_STATES: ReadonlyMap<string, ScriptState> = new Map();

/** The scripts of the dashboard shown, and how they run. */
export class ScriptsStore {
  private scripts: UserNodes = {};
  private runtime: ScriptRuntime | null = null;
  private stopRuntime: (() => void) | null = null;
  private globals: Readonly<Record<string, unknown>> = {};
  private readonly listeners = new Set<() => void>();
  private readonly stateListeners = new Set<() => void>();
  /** Keeps a change made here with the dashboard. */
  onChange: (next: UserNodes) => void = () => {};

  constructor(private readonly makeRuntime: () => ScriptRuntime) {}

  get = (): UserNodes => this.scripts;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Replaces every script; kept with the dashboard. */
  set = (next: UserNodes): void => {
    if (JSON.stringify(next) === JSON.stringify(this.scripts)) return;
    this.replace(next);
    this.onChange(next);
  };

  /** How each script runs now, by id. */
  state = (): ReadonlyMap<string, ScriptState> =>
    this.runtime?.state() ?? NO_STATES;

  subscribeState = (listener: () => void): (() => void) => {
    this.stateListeners.add(listener);
    return () => this.stateListeners.delete(listener);
  };

  /** Messages left out so far because the scripts did not keep up. */
  dropped = (): number => this.runtime?.dropped ?? 0;

  /** Compiles `script` against the source's types without running it. */
  check = (script: UserScript): Promise<Compiled> => {
    const runtime = this.ensureRuntime();
    return runtime.check(script);
  };

  /** What the dashboard holds now, as when it is read again or another is shown. */
  replace(scripts: UserNodes): void {
    if (JSON.stringify(scripts) === JSON.stringify(this.scripts)) return;
    this.scripts = scripts;
    for (const listener of this.listeners) listener();
    if (Object.keys(scripts).length === 0) {
      this.letGo();
      return;
    }
    this.ensureRuntime().setScripts(scripts);
  }

  /** The dashboard's variables, which each script is given. */
  setGlobals(globals: Readonly<Record<string, unknown>>): void {
    this.globals = globals;
    this.runtime?.setGlobals(globals);
  }

  /** Stops every script. */
  dispose(): void {
    this.letGo();
  }

  private ensureRuntime(): ScriptRuntime {
    if (this.runtime) return this.runtime;
    const runtime = this.makeRuntime();
    runtime.setGlobals(this.globals);
    this.stopRuntime = runtime.subscribe(() => {
      for (const listener of this.stateListeners) listener();
    });
    this.runtime = runtime;
    return runtime;
  }

  private letGo(): void {
    this.stopRuntime?.();
    this.stopRuntime = null;
    this.runtime?.dispose();
    this.runtime = null;
    for (const listener of this.stateListeners) listener();
  }
}
