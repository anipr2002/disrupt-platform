/**
 * Which plots exist, which signals each one shows, and which plot is being edited.
 *
 * Every function here takes a layout and returns a new one, so the rules can be
 * tested on their own and React can tell when something changed.
 *
 * Signals are remembered by name, not by the engine's numeric id: ids are handed out
 * afresh each time the engine starts, and a saved layout has to outlive that.
 */

import { MAX_SIGNALS_PER_PLOT } from "./palette";

/** One signal in a plot, and which of the plot's colours it is drawn in. */
export interface PlotSignal {
  name: string;
  /** Index into the series colours. Kept while the signal stays in the plot. */
  slot: number;
}

/** What span of values a plot shows. */
export type ValueRange =
  | { mode: "auto" }
  | { mode: "manual"; lo: number; hi: number };

export interface Plot {
  id: string;
  signals: PlotSignal[];
  range: ValueRange;
}

export interface Layout {
  plots: Plot[];
  /** The plot that clicking a signal adds to or removes from. */
  active: string | null;
}

const EMPTY: Layout = { plots: [], active: null };

const isValidRange = (range: ValueRange) =>
  range.mode === "auto" ||
  (Number.isFinite(range.lo) &&
    Number.isFinite(range.hi) &&
    range.lo < range.hi);

function updatePlot(
  layout: Layout,
  plotId: string,
  change: (plot: Plot) => Plot,
): Layout {
  return {
    ...layout,
    plots: layout.plots.map((plot) =>
      plot.id === plotId ? change(plot) : plot,
    ),
  };
}

/** What to show before anything has been saved: the first four signals, a plot each. */
export function defaultLayout(signalNames: readonly string[]): Layout {
  const plots = signalNames.slice(0, 4).map(
    (name, index): Plot => ({
      id: `plot-${index + 1}`,
      signals: [{ name, slot: 0 }],
      range: { mode: "auto" },
    }),
  );
  return { plots, active: plots[0]?.id ?? null };
}

/** Adds an empty plot at the end and makes it the active one. */
export function addPlot(layout: Layout, id: string): Layout {
  return {
    plots: [...layout.plots, { id, signals: [], range: { mode: "auto" } }],
    active: id,
  };
}

/** Removes a plot. If it was active, its neighbour becomes active. */
export function removePlot(layout: Layout, plotId: string): Layout {
  const index = layout.plots.findIndex((plot) => plot.id === plotId);
  if (index < 0) return layout;
  const plots = layout.plots.filter((plot) => plot.id !== plotId);
  const active =
    layout.active === plotId
      ? (plots[index]?.id ?? plots[index - 1]?.id ?? null)
      : layout.active;
  return { plots, active };
}

/** Moves a plot one place up (`-1`) or down (`1`). */
export function movePlot(layout: Layout, plotId: string, by: -1 | 1): Layout {
  const from = layout.plots.findIndex((plot) => plot.id === plotId);
  const to = from + by;
  if (from < 0 || to < 0 || to >= layout.plots.length) return layout;
  const plots = [...layout.plots];
  [plots[from], plots[to]] = [plots[to], plots[from]];
  return { ...layout, plots };
}

export function setActive(layout: Layout, plotId: string): Layout {
  return layout.plots.some((plot) => plot.id === plotId)
    ? { ...layout, active: plotId }
    : layout;
}

/**
 * Adds a signal to the active plot, or removes it if it is already there.
 *
 * A signal keeps its colour for as long as it stays in a plot, so removing one never
 * repaints the others. A new signal takes the first colour that is free. A full plot
 * takes no more. With no plots at all, a first one is made, with the id `newPlotId`.
 */
export function toggleSignal(
  layout: Layout,
  name: string,
  newPlotId: string,
): Layout {
  const active = layout.plots.find((plot) => plot.id === layout.active);
  if (!active) {
    if (layout.plots.length > 0) return layout;
    return toggleSignal(addPlot(EMPTY, newPlotId), name, newPlotId);
  }
  if (active.signals.some((signal) => signal.name === name)) {
    return removeSignal(layout, active.id, name);
  }
  if (active.signals.length >= MAX_SIGNALS_PER_PLOT) return layout;

  const used = new Set(active.signals.map((signal) => signal.slot));
  let slot = 0;
  while (used.has(slot)) slot++;
  return updatePlot(layout, active.id, (plot) => ({
    ...plot,
    signals: [...plot.signals, { name, slot }],
  }));
}

/**
 * Makes sure a signal is plotted somewhere: left alone if any plot holds it, and
 * otherwise given a plot of its own at the top, which becomes the active one, with
 * the id `newPlotId`.
 */
export function showSignal(
  layout: Layout,
  name: string,
  newPlotId: string,
): Layout {
  const plotted = layout.plots.some((plot) =>
    plot.signals.some((signal) => signal.name === name),
  );
  if (plotted) return layout;
  return {
    plots: [
      { id: newPlotId, signals: [{ name, slot: 0 }], range: { mode: "auto" } },
      ...layout.plots,
    ],
    active: newPlotId,
  };
}

export function removeSignal(
  layout: Layout,
  plotId: string,
  name: string,
): Layout {
  return updatePlot(layout, plotId, (plot) => ({
    ...plot,
    signals: plot.signals.filter((signal) => signal.name !== name),
  }));
}

/** Sets a plot's value range. A fixed range that makes no sense is ignored. */
export function setRange(
  layout: Layout,
  plotId: string,
  range: ValueRange,
): Layout {
  if (!isValidRange(range)) return layout;
  return updatePlot(layout, plotId, (plot) => ({ ...plot, range }));
}

export function serializeLayout(layout: Layout): string {
  return JSON.stringify(layout);
}

/**
 * Reads a saved layout, or returns null if there is none or it cannot be trusted.
 * Saved text can be from an older version or edited by hand, so every field is
 * checked: a layout that is only partly right is treated as no layout.
 */
export function parseLayout(text: string | null): Layout | null {
  if (text === null) return null;
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isRecord(raw) || !Array.isArray(raw.plots)) return null;

  const plots: Plot[] = [];
  for (const plot of raw.plots) {
    const read = readPlot(plot);
    if (!read) return null;
    plots.push(read);
  }
  const active =
    typeof raw.active === "string" && plots.some((p) => p.id === raw.active)
      ? raw.active
      : null;
  return { plots, active };
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;

function readPlot(raw: unknown): Plot | null {
  if (!isRecord(raw) || typeof raw.id !== "string") return null;
  if (!Array.isArray(raw.signals) || !isRecord(raw.range)) return null;

  const signals: PlotSignal[] = [];
  for (const signal of raw.signals) {
    if (!isRecord(signal) || typeof signal.name !== "string") return null;
    const slot = signal.slot;
    if (
      typeof slot !== "number" ||
      !Number.isInteger(slot) ||
      slot < 0 ||
      slot >= MAX_SIGNALS_PER_PLOT
    ) {
      return null;
    }
    signals.push({ name: signal.name, slot });
  }

  let range: ValueRange;
  if (raw.range.mode === "auto") {
    range = { mode: "auto" };
  } else if (
    raw.range.mode === "manual" &&
    typeof raw.range.lo === "number" &&
    typeof raw.range.hi === "number"
  ) {
    range = { mode: "manual", lo: raw.range.lo, hi: raw.range.hi };
    if (!isValidRange(range)) return null;
  } else {
    return null;
  }
  return { id: raw.id, signals, range };
}
