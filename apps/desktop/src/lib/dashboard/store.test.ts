import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { KeptDashboards } from "@/lib/datalink/client";
import type { Dashboard } from "./layout";
import { type DashboardLink, DashboardStore, SAVE_AFTER_MS } from "./store";

const dashboard = (id: string, name = id): Dashboard => ({
  id,
  name,
  layout: null,
});

/** An engine that keeps dashboards in memory, as the real one keeps them in files. */
class FakeEngine implements DashboardLink {
  revision = 1;
  shown: string | null = null;
  kept: Dashboard[] = [];
  saves: { dashboard: Dashboard; show: boolean }[] = [];
  /** Replies held back until let go, to answer out of order. */
  held: (() => void)[] = [];
  hold = false;

  private reply(): KeptDashboards {
    return {
      kept: true,
      revision: this.revision,
      shown: this.shown,
      dashboards: structuredClone(this.kept),
    };
  }

  private answer<T>(value: () => T): Promise<T> {
    if (!this.hold) return Promise.resolve(value());
    return new Promise((resolve) => this.held.push(() => resolve(value())));
  }

  dashboards(_machine: string, since?: number) {
    const unchanged = since === this.revision;
    const reply = this.reply();
    return this.answer(() =>
      unchanged ? { ...reply, shown: null, dashboards: null } : reply,
    );
  }

  saveDashboard(_machine: string, dashboard: unknown, show = false) {
    const saved = structuredClone(dashboard as Dashboard);
    this.saves.push({ dashboard: saved, show });
    const index = this.kept.findIndex((d) => d.id === saved.id);
    if (index >= 0) this.kept[index] = saved;
    else this.kept.push(saved);
    if (show || this.shown === null) this.shown = saved.id;
    this.revision++;
    return this.answer(() => this.reply());
  }

  deleteDashboard(_machine: string, id: string) {
    this.kept = this.kept.filter((d) => d.id !== id);
    this.revision++;
    return this.answer(() => this.reply());
  }

  showDashboard(_machine: string, id: string) {
    this.shown = id;
    this.revision++;
    return this.answer(() => this.reply());
  }
}

describe("DashboardStore", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("should read what the engine keeps, showing the one it says", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a"), dashboard("b")];
    engine.shown = "b";
    const store = new DashboardStore(engine, "m");

    await store.refresh();

    expect(store.current()).toMatchObject({
      ready: true,
      kept: true,
      shown: "b",
    });
    expect(store.current().dashboards.map((d) => d.id)).toEqual(["a", "b"]);
  });

  it("should take a dashboard an agent wrote, and show it when it is shown", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    await engine.saveDashboard("m", dashboard("agent-1", "Arm"), true);
    await store.refresh();

    expect(store.current().shown).toBe("agent-1");
  });

  it("should change a dashboard at once and write it once after the last change", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    for (const name of ["A", "Ar", "Arm"])
      store.change("a", (d) => ({ ...d, name }));

    expect(store.current().dashboards[0].name).toBe("Arm");
    await vi.advanceTimersByTimeAsync(SAVE_AFTER_MS - 1);
    expect(engine.saves).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(engine.saves).toEqual([
      { dashboard: { id: "a", name: "Arm", layout: null }, show: false },
    ]);
  });

  it("should not let a read asked for before a change undo it", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    const store = new DashboardStore(engine, "m");
    await store.refresh();
    engine.revision++;

    engine.hold = true;
    const reading = store.refresh();
    store.change("a", (d) => ({ ...d, name: "Arm" }));
    for (const answer of engine.held) answer();
    await reading;

    expect(store.current().dashboards[0].name).toBe("Arm");
  });

  it("should keep dashboards in the page alone when the engine keeps none", async () => {
    const engine = new FakeEngine();
    engine.dashboards = async () => ({
      kept: false,
      revision: 1,
      shown: null,
      dashboards: [],
    });
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    await store.create(dashboard("a"));
    store.change("a", (d) => ({ ...d, name: "Arm" }));
    await vi.advanceTimersByTimeAsync(SAVE_AFTER_MS);

    expect(store.current()).toMatchObject({ kept: false, shown: "a" });
    expect(store.current().dashboards[0].name).toBe("Arm");
    expect(engine.saves).toEqual([]);
  });

  it("should show the next one when the one shown is deleted", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a"), dashboard("b"), dashboard("c")];
    engine.shown = "b";
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    await store.remove("b");

    expect(store.current().shown).toBe("c");
    expect(engine.kept.map((d) => d.id)).toEqual(["a", "c"]);
  });

  it("should say why a write failed", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    engine.saveDashboard = async () => {
      throw new Error("a dashboard needs a name");
    };
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    store.change("a", (d) => ({ ...d, name: "" }));
    await vi.advanceTimersByTimeAsync(SAVE_AFTER_MS);

    expect(store.current().problem).toBe("a dashboard needs a name");
  });

  it("should write a change still waiting when the page closes", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    store.change("a", (d) => ({ ...d, name: "Arm" }));
    store.stop();

    expect(engine.saves.map((s) => s.dashboard.name)).toEqual(["Arm"]);
  });

  it("should take answers again when the page opens again on the same store", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a")];
    const store = new DashboardStore(engine, "m");

    store.start();
    store.stop();
    store.start();
    await store.refresh();

    expect(store.current().dashboards.map((d) => d.id)).toEqual(["a"]);
  });

  it("should show a dashboard and tell the engine", async () => {
    const engine = new FakeEngine();
    engine.kept = [dashboard("a"), dashboard("b")];
    const store = new DashboardStore(engine, "m");
    await store.refresh();

    await store.show("b");

    expect([store.current().shown, engine.shown]).toEqual(["b", "b"]);
  });
});
