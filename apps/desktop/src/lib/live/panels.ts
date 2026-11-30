/**
 * What a bridge's dashboard does with its panels: showing a topic's latest message from
 * the topic list, and where each plotted path's numbers are. Kept free of React so the
 * rules can be tested.
 */

import {
  activate,
  addPanel,
  type Node,
  type Panel,
  panelsOf,
  type Zone,
} from "@/lib/dashboard/layout";
import { freshPanelId } from "@/lib/dashboard/panels";
import { type PlotConfig, shownSeries } from "@/panels/plot/config";
import rawMessages from "@/panels/raw-messages";
import type { PlotStatus } from "./bridge";
import { topicOfPath } from "./panel-data";

/** The registry's Raw Messages panel (`src/panels/raw-messages/`), by Foxglove's type. */
export const RAW_MESSAGES = "RawMessages";

/** The message path a Raw Messages panel shows, of either kind; null for any other panel. */
function rawPathOf(panel: Panel): string | null {
  if (panel.kind === "raw_messages") return panel.topic;
  if (panel.kind !== "panel" || panel.type !== RAW_MESSAGES) return null;
  const path = panel.config.topicPath;
  return typeof path === "string" ? path : null;
}

/**
 * `layout` showing the latest message on `topic`: the Raw Messages panel already showing
 * exactly that topic, brought to the front of its stack, or a new one of the registry's
 * beside `near`, on its `zone` side.
 */
export function showTopic(
  layout: Node | null,
  topic: string,
  near: string | null,
  random: () => string,
  zone: Zone = "right",
): { layout: Node; id: string } {
  const existing = panelsOf(layout).find((panel) => rawPathOf(panel) === topic);
  if (existing && layout) {
    return { layout: activate(layout, existing.id) ?? layout, id: existing.id };
  }
  const panel: Panel = {
    kind: "panel",
    id: freshPanelId(RAW_MESSAGES, layout, random),
    type: RAW_MESSAGES,
    config: { ...structuredClone(rawMessages.defaultConfig), topicPath: topic },
  };
  return { layout: addPanel(layout, panel, near, zone), id: panel.id };
}

/** The engine signal of each path plotted, by path. */
export function signalsByPath(
  plots: readonly PlotStatus[],
): Map<string, number> {
  const ids = new Map<string, number>();
  for (const plot of plots) {
    if (plot.signal !== null) ids.set(plot.path, plot.signal);
  }
  return ids;
}

/** Why a path is not plotted, by path. */
export function problemsByPath(
  plots: readonly PlotStatus[],
): Map<string, string> {
  const why = new Map<string, string>();
  for (const plot of plots) {
    if (plot.problem !== null) why.set(plot.path, plot.problem);
  }
  return why;
}

/** The topics shown in Raw Messages panels, of either kind, to mark in the topic list. */
export function shownTopics(layout: Node | null): Set<string> {
  return new Set(
    panelsOf(layout).flatMap((panel) => {
      const path = rawPathOf(panel);
      return path ? [topicOfPath(path)] : [];
    }),
  );
}

/** Every path a Plot on the dashboard draws, in its colour there, each path once. */
export function plottedPaths(
  layout: Node | null,
): { path: string; color: string }[] {
  const seen = new Set<string>();
  return panelsOf(layout).flatMap((panel) => {
    if (panel.kind !== "panel" || panel.type !== "Plot") return [];
    return shownSeries(panel.config as unknown as PlotConfig)
      .filter((series) => !seen.has(series.path) && seen.add(series.path))
      .map(({ path, color }) => ({ path, color }));
  });
}
