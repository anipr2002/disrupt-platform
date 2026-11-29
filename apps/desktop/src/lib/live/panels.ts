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
} from "@/lib/dashboard/layout";
import { freshPanelId } from "@/lib/dashboard/panels";
import type { PlotStatus } from "./bridge";

/**
 * `layout` showing the latest message on `topic`: the Raw Messages panel already
 * showing it, brought to the front of its stack, or a new one beside `near`.
 */
export function showTopic(
  layout: Node | null,
  topic: string,
  near: string | null,
  random: () => string,
): { layout: Node; id: string } {
  const existing = panelsOf(layout).find(
    (panel) => panel.kind === "raw_messages" && panel.topic === topic,
  );
  if (existing && layout) {
    return { layout: activate(layout, existing.id) ?? layout, id: existing.id };
  }
  const panel: Panel = {
    kind: "raw_messages",
    id: freshPanelId("raw_messages", layout, random),
    topic,
  };
  return { layout: addPanel(layout, panel, near, "right"), id: panel.id };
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

/** The topics shown in Raw Messages panels, to mark in the topic list. */
export function shownTopics(layout: Node | null): Set<string> {
  return new Set(
    panelsOf(layout).flatMap((panel) =>
      panel.kind === "raw_messages" ? [panel.topic] : [],
    ),
  );
}
