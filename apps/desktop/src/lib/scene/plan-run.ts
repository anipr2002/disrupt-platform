/**
 * Running the operator's own plan, shared by the plan card's Run button and the
 * Scene's Enter key so both are the same run: one at a time, its outcome said on the
 * card, and the plan let go of once the arm has gone through it. The engine checks the
 * arm still stands where the plan starts before anything moves, and a stop wins over
 * the run as over any command. Agents' plans are not run from here: they are allowed in
 * their requests, under their rules.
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

export class PlanRuns {
  private state: RunState | null = null;
  private readonly listeners = new Set<() => void>();

  constructor(
    /** Why a run did not finish, as a sentence. */
    private readonly describe: (error: unknown) => string,
    private readonly preview: PlanPreview = planPreview,
  ) {}

  /** The last run asked for, or null. */
  current = (): RunState | null => this.state;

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
    for (const listener of this.listeners) listener();
  }
}

/** The one the app shares. */
export const planRuns = new PlanRuns(errorSentence);
