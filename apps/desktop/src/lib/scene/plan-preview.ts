/**
 * Which plan the Scene shows, and where along it: shared between the agent requests,
 * which hold the plans agents are waiting on, the Scene's own planning, and the
 * Scene's layer that draws the plan. No React here; components follow it with
 * `useSyncExternalStore` and the layer subscribes.
 *
 * A plan an agent is waiting on comes first, the oldest of them, since the operator
 * has to decide on it; the operator's own plan shows when none is waiting. A plan is
 * first shown at its last step, where the arm would end up.
 *
 * A recording played back has a store of its own, `recordedPreview`, so a plan it
 * holds never reaches the live Scene or the agents' requests: its Scene's plan layer
 * puts there the plan recorded by the moment shown, with what had become of it then.
 */

import { lastPosition, type Plan } from "./plan";

/** A plan shown, and who asked for it. */
export interface Preview {
  plan: Plan;
  /** The agent waiting on it, or null for the operator's own. */
  agent: string | null;
  /** The agent's call waiting on it, or null. */
  call: number | null;
  /**
   * For a plan a recording holds, what had become of it by the moment shown, as a
   * sentence; absent for a plan of the machine now.
   */
  recorded?: string;
}

/** The plan to show: the oldest an agent waits on, else the operator's own. */
export function chosen(
  asked: readonly Preview[],
  own: Preview | null,
): Preview | null {
  const oldest = [...asked].sort((a, b) => (a.call ?? 0) - (b.call ?? 0))[0];
  return oldest ?? own;
}

export class PlanPreview {
  private asked: Preview[] = [];
  private own: Preview | null = null;
  private shown: Preview | null = null;
  private position = 0;
  private readonly listeners = new Set<() => void>();

  /** The plans agents wait on now, replacing those set before. */
  setAsked(previews: readonly Preview[]): void {
    const same =
      previews.length === this.asked.length &&
      previews.every(
        (p, i) =>
          p.plan.plan === this.asked[i]?.plan.plan &&
          p.call === this.asked[i]?.call,
      );
    if (same) return;
    this.asked = [...previews];
    this.choose();
  }

  /** The operator's own plan, or null to stop showing it. */
  setOwn(preview: Preview | null): void {
    this.own = preview;
    this.choose();
  }

  /** The operator's own plan, if any. */
  ownPlan(): Preview | null {
    return this.own;
  }

  /** The plan shown, or null. */
  current(): Preview | null {
    return this.shown;
  }

  /** Where along the shown plan the Scene shows the arm: see `jointsAt`. */
  at(): number {
    return this.position;
  }

  /** Shows the arm at `position` along the shown plan. */
  moveTo(position: number): void {
    if (!this.shown || position === this.position) return;
    this.position = Math.min(
      Math.max(position, 0),
      lastPosition(this.shown.plan),
    );
    this.tell();
  }

  /** Calls `listener` whenever the plan shown or the position changes. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private choose(): void {
    const next = chosen(this.asked, this.own);
    const changed = next?.plan.plan !== this.shown?.plan.plan;
    this.shown = next;
    if (changed) this.position = next ? lastPosition(next.plan) : 0;
    this.tell();
  }

  private tell(): void {
    for (const listener of this.listeners) listener();
  }
}

/** The one the app shares. */
export const planPreview = new PlanPreview();

/** The plan a recording played back shows: only looked at, never run. */
export const recordedPreview = new PlanPreview();
