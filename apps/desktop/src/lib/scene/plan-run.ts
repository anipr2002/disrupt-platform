/**
 * Running the operator's own plan, shared by the plan card's Run button and the
 * Scene's Enter key so both are the same run: one at a time, its outcome said on the
 * card, and the plan let go of once the arm has gone through it. The engine checks the
 * arm still stands where the plan starts before anything moves, and a stop wins over
 * the run as over any command. Agents' plans are not run from here: they are allowed in
 * their requests, under their rules.
 *
 * The first run on each machine since the page opened is asked about first, once, in
 * place (`request`): the person is told the speed limit it will run at, and a second
 * Run or Enter for the same plan runs it. Later runs on that machine go at once.
 */

import { errorSentence } from "../workbench/sentence";
import { type PlanPreview, planPreview } from "./plan-preview";

/** The run the Scene knows of: of which plan, whether it is going, and how it ended. */
export interface RunState {
  plan: number;
  running: boolean;
  /** Why it did not finish, as a sentence; null while running or once it finished. */
  outcome: string | null;
}

/** A first run on a machine waiting for the person to say to go ahead. */
export interface Confirming {
  plan: number;
  /** The machine, by its address. */
  machine: string;
}

export class PlanRuns {
  private state: RunState | null = null;
  private waiting: Confirming | null = null;
  /** The machines a run has been confirmed on since the page opened. */
  private readonly confirmedOn = new Set<string>();
  private readonly listeners = new Set<() => void>();

  constructor(
    /** Why a run did not finish, as a sentence. */
    private readonly describe: (error: unknown) => string,
    private readonly preview: PlanPreview = planPreview,
  ) {}

  /** The last run asked for, or null. */
  current = (): RunState | null => this.state;

  /** The first run on a machine waiting to be confirmed, or null. */
  confirming = (): Confirming | null => this.waiting;

  /**
   * Runs plan `plan` on `machine` by `start`, as `run` does, unless nothing has been
   * run on that machine since the page opened: then only asks, and a second request
   * for the same plan on the same machine runs it. Says `"asked"` when it only asked.
   */
  request(
    plan: number,
    machine: string,
    start: () => Promise<void>,
  ): "asked" | Promise<boolean> {
    if (this.state?.running) return Promise.resolve(false);
    const asked =
      this.waiting?.plan === plan && this.waiting.machine === machine;
    if (!this.confirmedOn.has(machine) && !asked) {
      this.waiting = { plan, machine };
      this.tell();
      return "asked";
    }
    this.confirmedOn.add(machine);
    this.waiting = null;
    return this.run(plan, start);
  }

  /** Stops waiting for a first run to be confirmed, as when the goal is dropped. */
  cancel(): void {
    if (this.waiting === null) return;
    this.waiting = null;
    this.tell();
  }

  /**
   * Runs plan `plan` by `start`, unless a run is going already. Says whether the arm
   * went through the whole plan. Once it has, the plan is let go of if it is still the
   * operator's own, since the arm now stands where it ended.
   */
  async run(plan: number, start: () => Promise<void>): Promise<boolean> {
    if (this.state?.running) return false;
    this.set({ plan, running: true, outcome: null });
    try {
      await start();
      this.set({ plan, running: false, outcome: null });
      if (this.preview.ownPlan()?.plan.plan === plan) this.preview.setOwn(null);
      return true;
    } catch (error) {
      this.set({ plan, running: false, outcome: this.describe(error) });
      return false;
    }
  }

  /** Calls `listener` whenever a run starts or ends. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private set(state: RunState): void {
    this.state = state;
    this.tell();
  }

  private tell(): void {
    for (const listener of this.listeners) listener();
  }
}

/** The one the app shares. */
export const planRuns = new PlanRuns(errorSentence);
