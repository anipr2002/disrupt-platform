/**
 * Plans move mode's goal, newest first: the goal set when a drag ends is planned, and
 * a goal set again, or dropped, while a plan is still being made supersedes it, so an
 * answer for an older goal is never shown for a newer one.
 *
 * Only one plan is asked for at a time. The engine cannot call a plan off once asked,
 * and viam-server's planner is busy for tens to hundreds of milliseconds with each
 * (`docs/learnings.md`), so asking again at once would only slow both. A goal set while
 * one is being planned waits, replacing any goal already waiting, and is asked for as
 * soon as the answer in flight comes back, which is then thrown away.
 *
 * No React or page here; the Scene follows it with `useSyncExternalStore`.
 */

import type { Goal, Plan } from "./plan";

/** Where move mode's goal stands. */
export type GoalState =
  | { kind: "none" }
  | {
      kind: "planning";
      arm: string;
      goal: Goal;
      /** When the plan was asked for, by `now`. */
      since: number;
    }
  | {
      kind: "planned";
      arm: string;
      goal: Goal;
      plan: Plan;
      since: number;
      /** When the answer came, by `now`. */
      answered: number;
    }
  | {
      kind: "failed";
      arm: string;
      goal: Goal;
      /** Why, as a sentence. */
      problem: string;
      since: number;
      answered: number;
    };

const NONE: GoalState = { kind: "none" };

interface Asked {
  arm: string;
  goal: Goal;
  since: number;
  /** The ask it belongs to; an answer for any other is stale. */
  seq: number;
}

export class GoalPlanner {
  private state: GoalState = NONE;
  /** Counts every goal set and every drop; an answer carries the count it was asked at. */
  private seq = 0;
  private flying = false;
  private waiting: Asked | null = null;
  private readonly listeners = new Set<() => void>();

  constructor(
    /** Asks the engine to plan `arm`'s move to `goal`. */
    private readonly ask: (arm: string, goal: Goal) => Promise<Plan>,
    /** Why a plan failed, as a sentence. */
    private readonly describe: (error: unknown) => string,
    private readonly now: () => number = () => performance.now(),
  ) {}

  /** Where the goal stands now. */
  current = (): GoalState => this.state;

  /** Plans `arm`'s move to `goal`, superseding any goal set before. */
  plan(arm: string, goal: Goal): void {
    this.seq += 1;
    const since = this.now();
    this.state = { kind: "planning", arm, goal, since };
    this.waiting = { arm, goal, since, seq: this.seq };
    this.send();
    this.tell();
  }

  /** Forgets the goal, and any plan made or being made for it. */
  drop(): void {
    this.seq += 1;
    this.waiting = null;
    if (this.state.kind === "none") return;
    this.state = NONE;
    this.tell();
  }

  /** Whether a plan is being made, for whatever goal. */
  get busy(): boolean {
    return this.flying;
  }

  /** Calls `listener` whenever the goal's state changes. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private send(): void {
    if (this.flying || !this.waiting) return;
    const asked = this.waiting;
    this.waiting = null;
    this.flying = true;
    this.ask(asked.arm, asked.goal)
      .then(
        (plan) => this.answer(asked, { plan }),
        (error: unknown) =>
          this.answer(asked, { problem: this.describe(error) }),
      )
      .finally(() => {
        this.flying = false;
        this.send();
      });
  }

  private answer(
    asked: Asked,
    result: { plan: Plan } | { problem: string },
  ): void {
    if (asked.seq !== this.seq) return;
    const { arm, goal, since } = asked;
    const answered = this.now();
    this.state =
      "plan" in result
        ? { kind: "planned", arm, goal, plan: result.plan, since, answered }
        : {
            kind: "failed",
            arm,
            goal,
            problem: result.problem,
            since,
            answered,
          };
    this.tell();
  }

  private tell(): void {
    for (const listener of this.listeners) listener();
  }
}
