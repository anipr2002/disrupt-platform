/**
 * One machine's dashboards as the page holds them: read from the engine, asked again
 * now and then so one an agent writes appears, and changed here at once, each change
 * written back a moment later so a divider dragged across the page is one write, not a
 * hundred.
 *
 * Kept free of React so the rules can be tested; `useDashboards` gives it to the page.
 */

import type { KeptDashboards } from "@/lib/datalink/client";
import { type Dashboard, loadDashboard } from "./layout";

/** What the store needs of the data link. */
export interface DashboardLink {
  dashboards(machine: string, since?: number): Promise<KeptDashboards>;
  saveDashboard(
    machine: string,
    dashboard: unknown,
    show?: boolean,
  ): Promise<KeptDashboards>;
  deleteDashboard(machine: string, id: string): Promise<KeptDashboards>;
  showDashboard(machine: string, id: string): Promise<KeptDashboards>;
}

export interface DashboardState {
  /** False until the engine has answered once. */
  ready: boolean;
  /** Whether the engine keeps dashboards; when not, they last while the page is open. */
  kept: boolean;
  /** The one shown, always one of `dashboards` when there are any. */
  shown: string | null;
  dashboards: Dashboard[];
  /** Why the last read or write failed, if it did. */
  problem: string | null;
}

/** How long after the last change a dashboard is written. */
export const SAVE_AFTER_MS = 300;

const EMPTY: DashboardState = {
  ready: false,
  kept: false,
  shown: null,
  dashboards: [],
  problem: null,
};

const words = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

export class DashboardStore {
  private state: DashboardState = EMPTY;
  private readonly listeners = new Set<() => void>();
  private revision: number | undefined;
  /** Counts changes made here, so a read asked for before one is not taken over it. */
  private changes = 0;
  /** Changes not written yet, by dashboard. */
  private readonly unsaved = new Map<string, ReturnType<typeof setTimeout>>();
  private disposed = false;

  constructor(
    private readonly link: DashboardLink,
    readonly machine: string,
    private readonly saveAfterMs = SAVE_AFTER_MS,
  ) {}

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  current = (): DashboardState => this.state;

  private set(next: Partial<DashboardState>) {
    const merged = { ...this.state, ...next };
    const ids = merged.dashboards.map((d) => d.id);
    if (merged.shown === null || !ids.includes(merged.shown))
      merged.shown = ids[0] ?? null;
    this.state = merged;
    for (const listener of this.listeners) listener();
  }

  /** Takes what the engine keeps, leaving alone what was changed here since `asked`. */
  private take(reply: KeptDashboards, asked: number) {
    if (asked !== this.changes || this.unsaved.size > 0) {
      // Something changed here meanwhile: read again later, over the change.
      this.revision = undefined;
      return;
    }
    this.revision = reply.revision;
    if (reply.dashboards === null) return;
    this.set({
      ready: true,
      kept: reply.kept,
      shown: reply.shown,
      dashboards: reply.dashboards
        .map(loadDashboard)
        .filter((d): d is Dashboard => d !== null),
      problem: null,
    });
  }

  /** Asks the engine for what it keeps, if it changed since last asked. */
  async refresh(): Promise<void> {
    const asked = this.changes;
    try {
      const reply = await this.link.dashboards(this.machine, this.revision);
      if (this.disposed) return;
      if (!this.state.ready) {
        this.state = { ...this.state, ready: true, kept: reply.kept };
      }
      this.take(reply, asked);
    } catch (error) {
      if (!this.disposed) this.set({ ready: true, problem: words(error) });
    }
  }

  /** The dashboard `id`, if there is one. */
  find(id: string | null): Dashboard | undefined {
    return this.state.dashboards.find((d) => d.id === id);
  }

  /** Changes the dashboard `id` here at once, and writes it a moment later. */
  change(id: string, edit: (dashboard: Dashboard) => Dashboard): void {
    const before = this.find(id);
    if (!before) return;
    const after = edit(before);
    if (after === before) return;
    this.changes++;
    this.set({
      dashboards: this.state.dashboards.map((d) => (d.id === id ? after : d)),
    });
    if (!this.state.kept) return;
    const waiting = this.unsaved.get(id);
    if (waiting !== undefined) clearTimeout(waiting);
    this.unsaved.set(
      id,
      setTimeout(() => void this.write(id), this.saveAfterMs),
    );
  }

  /** Writes the dashboard `id` now, if a change to it is waiting. */
  private async write(id: string, show = false): Promise<void> {
    const waiting = this.unsaved.get(id);
    if (waiting !== undefined) clearTimeout(waiting);
    this.unsaved.delete(id);
    const dashboard = this.find(id);
    if (!dashboard || !this.state.kept) return;
    try {
      await this.link.saveDashboard(this.machine, dashboard, show);
      if (!this.disposed && this.state.problem) this.set({ problem: null });
    } catch (error) {
      if (!this.disposed) this.set({ problem: words(error) });
    }
  }

  /** Writes every change waiting, as the page closes. */
  flush(): void {
    for (const id of [...this.unsaved.keys()]) void this.write(id);
  }

  /** Adds `dashboard` and shows it. */
  async create(dashboard: Dashboard): Promise<void> {
    this.changes++;
    this.set({
      dashboards: [...this.state.dashboards, dashboard],
      shown: dashboard.id,
    });
    if (!this.state.kept) return;
    try {
      await this.link.saveDashboard(this.machine, dashboard, true);
    } catch (error) {
      if (!this.disposed) this.set({ problem: words(error) });
    }
  }

  /** Deletes the dashboard `id`. */
  async remove(id: string): Promise<void> {
    const waiting = this.unsaved.get(id);
    if (waiting !== undefined) clearTimeout(waiting);
    this.unsaved.delete(id);
    this.changes++;
    const index = this.state.dashboards.findIndex((d) => d.id === id);
    const left = this.state.dashboards.filter((d) => d.id !== id);
    this.set({
      dashboards: left,
      shown:
        this.state.shown === id
          ? (left[Math.min(index, left.length - 1)]?.id ?? null)
          : this.state.shown,
    });
    if (!this.state.kept) return;
    try {
      await this.link.deleteDashboard(this.machine, id);
    } catch (error) {
      if (!this.disposed) this.set({ problem: words(error) });
    }
  }

  /** Shows the dashboard `id`. */
  async show(id: string): Promise<void> {
    if (!this.find(id) || this.state.shown === id) return;
    this.changes++;
    this.set({ shown: id });
    if (!this.state.kept) return;
    try {
      await this.link.showDashboard(this.machine, id);
    } catch (error) {
      if (!this.disposed) this.set({ problem: words(error) });
    }
  }

  /** Takes answers from the engine again, after `stop`. */
  start(): void {
    this.disposed = false;
  }

  /**
   * Writes every change waiting and stops taking answers, as the page closes. The page
   * may open again on the same store, as React does twice in development.
   */
  stop(): void {
    this.flush();
    this.disposed = true;
  }
}
