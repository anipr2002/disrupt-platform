/**
 * The speed limit a plan runs at on the machine connected: the fastest any of the
 * arm's joints may go, in degrees a second, with an acceleration of twice that a
 * second. The engine keeps it for each machine while it runs, starting at 10 °/s, and
 * sends it to the arm with every run, from this window and from agents alike
 * (`disrupt_machine::MoveLimit`). This follows the limit for the page and changes it.
 *
 * The limit is a request to the arm's driver, and a driver may ignore it:
 * viam-server's own fake and simulated arms do (`docs/learnings.md`, 2026-11-23).
 *
 * No React or page here; the Scene follows it with `useSyncExternalStore`.
 */

import { errorSentence } from "../workbench/sentence";

/** The fastest any joint may go on a run. */
export interface MoveLimit {
  /** Degrees a second. */
  speedDegS: number;
  /** Degrees a second squared. */
  accelDegS2: number;
}

/** The lowest and highest speed limits the engine takes, in degrees a second. */
export const SLOWEST = 0.1;
export const FASTEST = 180;

/** What the limit says to a person who types one out of range. */
export const OUT_OF_RANGE = `Type a speed from ${SLOWEST} to ${FASTEST} °/s.`;

/** A speed exactly as it was set, with no rounding: 10, 12.5, 0.1. */
export function speedText(speedDegS: number): string {
  return String(speedDegS);
}

/** A speed typed, in degrees a second, or why it is not one the engine takes. */
export function parseSpeed(text: string): number | string {
  const trimmed = text.trim();
  if (!/^\d*\.?\d+$/.test(trimmed)) return OUT_OF_RANGE;
  const speed = Number(trimmed);
  return speed >= SLOWEST && speed <= FASTEST ? speed : OUT_OF_RANGE;
}

/** The engine's side of the limit: `DataLink`'s, or a stand-in in tests. */
export interface LimitLink {
  moveLimit(): Promise<MoveLimit>;
  setMoveLimit(speedDegS: number): Promise<MoveLimit>;
}

/** Where the limit stands for the page. */
export interface LimitState {
  /** The limit set, or null until the engine has said. */
  limit: MoveLimit | null;
  /** Why the last change was not made, as a sentence, or null. */
  problem: string | null;
}

const UNKNOWN: LimitState = { limit: null, problem: null };

export class MoveLimits {
  private state: LimitState = UNKNOWN;
  /** Counts asks, so an answer to an older one is never shown over a newer one. */
  private seq = 0;
  private readonly listeners = new Set<() => void>();

  /** Where the limit stands now. */
  current = (): LimitState => this.state;

  /** Asks `link` for the limit of the machine it is connected to. */
  async load(link: LimitLink): Promise<void> {
    const seq = ++this.seq;
    this.set(UNKNOWN);
    try {
      const limit = await link.moveLimit();
      if (seq === this.seq) this.set({ limit, problem: null });
    } catch (error) {
      if (seq === this.seq)
        this.set({ limit: null, problem: errorSentence(error) });
    }
  }

  /**
   * Sets the limit to the speed `typed`, if it is one. Says whether it was set; the
   * limit before stands otherwise, with why.
   */
  async change(link: LimitLink, typed: string): Promise<boolean> {
    const speed = parseSpeed(typed);
    const seq = ++this.seq;
    if (typeof speed === "string") {
      this.set({ limit: this.state.limit, problem: speed });
      return false;
    }
    try {
      const limit = await link.setMoveLimit(speed);
      if (seq === this.seq) this.set({ limit, problem: null });
      return true;
    } catch (error) {
      if (seq === this.seq)
        this.set({ limit: this.state.limit, problem: errorSentence(error) });
      return false;
    }
  }

  /** Forgets why a change was not made, as when the person starts again. */
  clearProblem(): void {
    if (this.state.problem !== null)
      this.set({ limit: this.state.limit, problem: null });
  }

  /** Calls `listener` whenever the limit, or why it was not changed, does. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private set(state: LimitState): void {
    this.state = state;
    for (const listener of this.listeners) listener();
  }
}

/** The one the app shares. */
export const moveLimits = new MoveLimits();
